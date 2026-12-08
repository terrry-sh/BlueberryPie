//! Execution of the compiled, closed project graph. There is no file loading
//! in the VM. Namespace ownership follows code even when a function is called
//! through an import from another module.

use super::{
    CodeObject, GcRef, HashMap, LocatedError, Object, Program, Rc, Span, Value, Vm, VmError,
    VmErrorKind,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectVmError {
    pub module: String,
    pub error: VmError,
}

#[derive(Debug)]
pub(super) struct Modules {
    code: HashMap<String, Rc<CodeObject>>,
    loaded: HashMap<String, GcRef>,
    error_module: Option<String>,
    propagating_from: Option<String>,
}

impl Modules {
    pub(super) fn roots(&self) -> impl Iterator<Item = Value> + '_ {
        self.loaded.values().copied().map(Value::Obj)
    }
}

impl Vm {
    /// Run the selected entry with fresh module namespaces. Imports execute
    /// lazily in source order and share one cache for this execution.
    pub fn run_project(
        &mut self,
        entry: &str,
        programs: impl IntoIterator<Item = (String, Program)>,
    ) -> Result<(), ProjectVmError> {
        let code: HashMap<_, _> = programs
            .into_iter()
            .map(|(name, program)| (name, Rc::new(program.module)))
            .collect();
        let Some(entry_code) = code.get(entry).cloned() else {
            return Err(ProjectVmError {
                module: entry.into(),
                error: missing_module(entry, Span::new(1, 1, 0)),
            });
        };
        self.project = Some(Modules {
            code,
            loaded: HashMap::new(),
            error_module: None,
            propagating_from: None,
        });
        let namespace = self.new_namespace(entry);
        self.push_module(entry_code, Some(namespace), None);
        let result = self.run_loop(0);
        let project = self.project.take().expect("running project");
        result.map_err(|error| ProjectVmError {
            module: project.error_module.unwrap_or_else(|| entry.into()),
            error,
        })
    }

    fn new_namespace(&mut self, name: &str) -> GcRef {
        self.heap.alloc_object(Object::Module {
            name: name.into(),
            globals: HashMap::new(),
        })
    }

    fn module_name(&self, namespace: GcRef) -> &str {
        let Object::Module { name, .. } = self.heap.get(namespace) else {
            unreachable!("module namespace");
        };
        name
    }

    pub(super) fn module_globals(&self, namespace: GcRef) -> &HashMap<String, Value> {
        let Object::Module { globals, .. } = self.heap.get(namespace) else {
            unreachable!("module namespace");
        };
        globals
    }

    pub(super) fn module_globals_mut(&mut self, namespace: GcRef) -> &mut HashMap<String, Value> {
        let Object::Module { globals, .. } = self.heap.get_mut(namespace) else {
            unreachable!("module namespace");
        };
        globals
    }

    pub(super) fn import_module(&mut self, name: &str, span: Span) -> Result<(), VmError> {
        let project = self
            .project
            .as_ref()
            .ok_or_else(|| missing_module(name, span))?;
        if let Some(namespace) = project.loaded.get(name) {
            self.stack.push(Value::Obj(*namespace));
            return Ok(());
        }
        if !project.code.contains_key(name) {
            return Err(missing_module(name, span));
        }
        // A package must start before its child. An import already being
        // initialized is visible via the cache, including during a cycle.
        for prefix in name
            .match_indices('.')
            .map(|(end, _)| &name[..end])
            .chain([name])
        {
            let project = self.project.as_ref().expect("running project");
            if project.loaded.contains_key(prefix) {
                continue;
            }
            let code = project.code.get(prefix).cloned();
            let namespace = self.new_namespace(prefix);
            self.project
                .as_mut()
                .expect("running project")
                .loaded
                .insert(prefix.into(), namespace);
            if let Some(code) = code {
                let requested = prefix == name;
                if !requested {
                    self.frames.last_mut().expect("import caller").ip -= 1;
                }
                self.push_module(code, Some(namespace), Some(requested));
                return Ok(());
            }
            // An admitted module may live inside a namespace package that
            // has no source initializer. Its namespace needs no VM frame.
            self.finish_import(namespace);
        }
        Ok(())
    }

    pub(super) fn finish_import(&mut self, namespace: GcRef) {
        let name = self.module_name(namespace);
        if let Some((parent, child)) = name.rsplit_once('.') {
            let child = child.to_owned();
            let project = self.project.as_ref().expect("running project");
            if let Some(parent) = project.loaded.get(parent).copied() {
                self.module_globals_mut(parent)
                    .insert(child, Value::Obj(namespace));
            }
        }
    }

    pub(super) fn fail_import(&mut self, namespace: GcRef) {
        let name = self.module_name(namespace).to_owned();
        self.project
            .as_mut()
            .expect("running project")
            .loaded
            .remove(&name);
    }

    pub(super) fn import_name(
        &self,
        module: Value,
        name: &str,
        span: Span,
    ) -> Result<Value, VmError> {
        let Value::Obj(namespace) = module else {
            unreachable!("IMPORT_NAME consumes an imported module");
        };
        self.module_globals(namespace)
            .get(name)
            .cloned()
            .ok_or_else(|| VmError {
                kind: VmErrorKind::Raised {
                    class: "ImportError",
                    message: format!(
                        "cannot import name '{name}' from '{}'",
                        self.module_name(namespace)
                    ),
                    cause: None,
                    suppress_context: false,
                },
                span,
            })
    }

    pub(super) fn locate_error(&mut self, error: VmError) -> LocatedError {
        let Some(project) = &mut self.project else {
            return LocatedError {
                error,
                module: None,
            };
        };
        let current = self
            .frames
            .last()
            .and_then(|frame| frame.namespace)
            .map(|namespace| {
                let Object::Module { name, .. } = self.heap.get(namespace) else {
                    unreachable!("module namespace");
                };
                name.clone()
            });
        let module = project.propagating_from.take().or(current);
        project.error_module = module.clone();
        LocatedError { error, module }
    }

    pub(super) fn propagate_error(&mut self, located: LocatedError) -> VmError {
        if let Some(project) = &mut self.project {
            project.propagating_from = located.module;
        }
        located.error
    }
}

fn missing_module(name: &str, span: Span) -> VmError {
    VmError {
        kind: VmErrorKind::Raised {
            class: "ModuleNotFoundError",
            message: format!("No module named '{name}'"),
            cause: None,
            suppress_context: false,
        },
        span,
    }
}
