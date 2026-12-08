//! Static analysis for ApplePie (M2, extended in M3): resolves every name to a
//! local slot, upvalue, or global index and rejects invalid programs with
//! stable diagnostics.
//!
//! Pipeline position (from M2.md): `source → lexer → parser → for-lowering →
//! applepie-analyser → compiler → bytecode → vm`. Input is the **lowered**
//! AST (post-`for`-lowering). The analyser absorbs the M1 `applepie-symbols`
//! crate: [`Access`]/[`ResolvedScope`]/[`Symbols`] and the resolution walk
//! live here, and the compiler consumes the resulting resolutions.
//!
//! Scope model (Python): the module plus arbitrarily nested functions (M3
//! adds nested `def` and `lambda`). A name assigned anywhere in a function
//! body is a local of that function. A free name in a function resolves
//! nearest-first against the locals of each enclosing function — an **upvalue**
//! — then the module's bindings, hoisted `def`s, and builtins (a global).
//! `def` names are hoisted at module level; a nested `def`/`lambda` name is a
//! local of its enclosing function, created at runtime by `MAKE_CLOSURE`.
//!
//! [`analyse`] returns an [`Analysis`]: the resolved [`Symbols`] plus any
//! [`Diagnostic`]s. An empty `diagnostics` list means analysis succeeded; the
//! CLI refuses to compile otherwise.
//!
//! Diagnostics (see M2.md):
//!
//! | Code | Condition |
//! | --- | --- |
//! | `E1001` | Name load has no visible binding (enclosing locals, module, hoisted `def`, or builtin) |
//! | `E1002` | Duplicate parameter name in one `def`/`lambda` |
//! | `E1003` | Function-local read before any textual assignment |
//! | `E1004` | `nonlocal` name has no binding in any enclosing function (or is a local/parameter of the declaring function) |
//! | `E1005` | A name is declared both `nonlocal` and `global`, or `global` while also being a parameter |

#![forbid(unsafe_code)]

use std::collections::{HashMap, HashSet};
use std::fmt;

use applepie_ast::{AssignTarget, Expr, Module, Stmt};
use applepie_token::Span;

/// How a name reference resolves: a fast local slot, an upvalue (a captured
/// variable from an enclosing function), or a global name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Local(usize),
    Upvalue(usize),
    Global(usize),
}

/// The resolved view of one code object's name space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedScope {
    /// `Some(name)` for a function (lambdas are `"<lambda>"`), `None` for the
    /// module scope.
    pub name: Option<String>,
    /// Local slots, parameters first, then remaining bindings in
    /// first-binding order. `slot == position in this vec`.
    pub locals: Vec<String>,
    /// Global names in first-use order. `index == position in this vec`.
    pub globals: Vec<String>,
    /// Upvalue names (captured from enclosing functions) in first-reference
    /// order. `index == position in this vec`.
    pub upvalues: Vec<String>,
    /// Index into [`Symbols::functions`] of the nearest enclosing function
    /// scope, or `None` for module-level functions.
    pub parent: Option<usize>,
    /// Indices into [`Symbols::functions`] of this scope's direct children
    /// (nested `def`s and `lambda`s), in source order. The module scope's
    /// children are its top-level functions and module-level lambdas.
    pub children: Vec<usize>,
    /// Number of parameters (0 for the module scope).
    pub param_count: usize,
}

impl ResolvedScope {
    pub fn local_count(&self) -> usize {
        self.locals.len()
    }

    pub fn local_index(&self, name: &str) -> Option<usize> {
        self.locals.iter().position(|n| n == name)
    }

    pub fn upvalue_index(&self, name: &str) -> Option<usize> {
        self.upvalues.iter().position(|n| n == name)
    }

    pub fn global_index(&self, name: &str) -> Option<usize> {
        self.globals.iter().position(|n| n == name)
    }

    /// Resolve a name to its access path: a bound name is a local, a captured
    /// name is an upvalue, anything else is a global. Every referenced name is
    /// recorded during analysis, so an unknown name here is a caller bug, not
    /// a lookup miss.
    pub fn resolve(&self, name: &str) -> Access {
        match self.local_index(name) {
            Some(i) => Access::Local(i),
            None => match self.upvalue_index(name) {
                Some(i) => Access::Upvalue(i),
                None => Access::Global(
                    self.global_index(name)
                        .unwrap_or_else(|| panic!("name `{name}` was never recorded")),
                ),
            },
        }
    }
}

impl fmt::Display for ResolvedScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.name {
            Some(name) => write!(f, "fn {name}: ")?,
            None => write!(f, "module: ")?,
        }
        write!(
            f,
            "params={} locals=[{}] upvalues=[{}] globals=[{}]",
            self.param_count,
            self.locals.join(", "),
            self.upvalues.join(", "),
            self.globals.join(", ")
        )
    }
}

/// The result of resolving an entire module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symbols {
    pub module: ResolvedScope,
    pub functions: Vec<ResolvedScope>,
}

impl Symbols {
    pub fn function(&self, name: &str) -> Option<&ResolvedScope> {
        self.functions
            .iter()
            .find(|s| s.name.as_deref() == Some(name))
    }
}

impl fmt::Display for Symbols {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{}", self.module)?;
        for func in &self.functions {
            writeln!(f, "{func}")?;
        }
        Ok(())
    }
}

/// Stable analysis diagnostic code (M2.md).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticCode {
    /// Name load has no visible binding.
    E1001,
    /// Duplicate parameter name in one `def`/`lambda`.
    E1002,
    /// Function-local read before any textual assignment.
    E1003,
    /// `nonlocal` name has no binding in any enclosing function (or is a
    /// local/parameter of the declaring function).
    E1004,
    /// A name is declared both `nonlocal` and `global`, or `global` while also
    /// being a parameter.
    E1005,
}

impl fmt::Display for DiagnosticCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DiagnosticCode::E1001 => write!(f, "E1001"),
            DiagnosticCode::E1002 => write!(f, "E1002"),
            DiagnosticCode::E1003 => write!(f, "E1003"),
            DiagnosticCode::E1004 => write!(f, "E1004"),
            DiagnosticCode::E1005 => write!(f, "E1005"),
        }
    }
}

/// One static-analysis error. `message` carries the code, e.g.
/// `error[E1001]: unresolved name `missing``; the CLI adds the
/// `file:line:col:` prefix when rendering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: DiagnosticCode,
    pub message: String,
    pub span: Span,
}

impl Diagnostic {
    pub fn render(&self, file: &str) -> String {
        format!(
            "{}:{}:{}: {}",
            file, self.span.line, self.span.col, self.message
        )
    }
}

/// The output of [`analyse`]: resolved symbols plus any diagnostics.
/// `diagnostics` being empty means analysis succeeded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Analysis {
    pub symbols: Symbols,
    pub diagnostics: Vec<Diagnostic>,
}

/// Resolve every name in a lowered module and collect diagnostics.
///
/// Walk rules (M2.md, "Scope and resolution model"; M3.md, "Scope and
/// resolution model"):
///
/// 1. **Module level:** a name load resolves when it is in the bindings seen
///    so far (order-sensitive), is a hoisted `def` name, or is a builtin;
///    otherwise `E1001`. An assignment resolves its RHS *before* inserting
///    the target, so module-level `x = x + 1` reports `E1001` on the RHS.
/// 2. **Function level:** locals are parameters plus every name assigned
///    anywhere in the body (whole-body pre-scan), including nested `def`
///    names. A load of a local that is not a parameter and has no assignment
///    textually preceding it reports `E1003` (flow-insensitive: suites count
///    as preceding bindings in source order).
/// 3. A free name in a function resolves nearest-first against the locals of
///    each enclosing function — an **upvalue** — then the whole module's
///    bindings (order-insensitive), hoisted `def`s, and builtins; otherwise
///    `E1001`.
/// 4. Transitive capture: when an inner function captures a name bound in a
///    non-parent enclosing function, every function on the path between them
///    implicitly gains the name as an upvalue too, so closures can forward it.
///    `E1003` never applies to upvalues (enclosing bindings are visible
///    regardless of order).
/// 5. Duplicate parameter names report `E1002` at the later parameter.
/// 6. Analysis continues after failures to emit multiple diagnostics.
pub fn analyse(module: &Module) -> Analysis {
    analyse_with_bindings(module, &HashSet::new())
}

/// As [`analyse`], but treats `predeclared` as module-level bindings that
/// already exist before the module runs. The REPL uses this: its persistent
/// VM accumulates globals across commands, so each command's analysis must
/// see the names bound by earlier commands. Predeclared names are visible to
/// both module-level loads and function-body free names.
pub fn analyse_with_bindings(module: &Module, predeclared: &HashSet<String>) -> Analysis {
    analyse_with_bindings_lifetime(module, predeclared)
}

fn analyse_with_bindings_lifetime(module: &Module, predeclared: &HashSet<String>) -> Analysis {
    let mut analyser = Analyser {
        diagnostics: Vec::new(),
        functions: Vec::new(),
        module_globals: Vec::new(),
        module_global_set: HashSet::new(),
        hoisted: HashSet::new(),
        all_bound: predeclared.clone(),
        builtins: ["print", "len", "push", "pop", "get", "has", "keys"]
            .into_iter()
            .map(String::from)
            .collect(),
        bound_now: predeclared.clone(),
    };

    // Pre-collect hoisted `def` names and the whole module's bindings for the
    // order-insensitive function-body free-name rule.
    collect_module_bindings(
        &module.stmts,
        &mut analyser.hoisted,
        &mut analyser.all_bound,
    );

    // Build the function tree (locals + nesting) before resolving names, so
    // enclosing scopes' local sets are available to every walk.
    let mut module_children = Vec::new();
    for stmt in &module.stmts {
        analyser.collect_children(stmt, None, &mut module_children);
    }

    // Resolve innermost-first so a child's upvalue capture can propagate
    // through its ancestors before they are resolved.
    for i in (0..analyser.functions.len()).rev() {
        analyser.resolve_function(i);
    }

    for stmt in &module.stmts {
        analyser.walk_module_stmt(stmt);
    }

    Analysis {
        symbols: Symbols {
            module: ResolvedScope {
                name: None,
                locals: Vec::new(),
                globals: analyser.module_globals,
                upvalues: Vec::new(),
                parent: None,
                children: module_children,
                param_count: 0,
            },
            functions: analyser
                .functions
                .into_iter()
                .map(FnInfo::into_scope)
                .collect(),
        },
        diagnostics: analyser.diagnostics,
    }
}

/// Where a name load is being resolved, and what the load may see.
#[derive(Clone, Copy)]
enum ResolveCtx<'a> {
    Module,
    Function {
        local_set: &'a HashSet<String>,
        /// Names declared `global` in this function: they resolve to module
        /// bindings regardless of any enclosing function's locals.
        global_set: &'a HashSet<String>,
        /// Names assigned textually before the current point (params at
        /// entry). Flow-insensitive: suites are walked in source order.
        bound: &'a HashSet<String>,
        /// Index into `Analyser::functions` of the function being walked.
        scope_idx: usize,
    },
}

/// Where a name use's global/upvalue bookkeeping lands.
#[derive(Clone, Copy)]
enum Sink {
    Module,
    Function(usize),
}

/// The AST of one function's body: a `def` body is statements, a `lambda`
/// body is a single expression.
#[derive(Clone, Copy)]
enum FnBody<'a> {
    Stmts(&'a [Stmt]),
    Expr(&'a Expr),
}

/// One function's analysis state: AST references, its own bindings, and the
/// resolution results filled in during the resolve pass.
struct FnInfo<'a> {
    name: String,
    body: FnBody<'a>,
    parent: Option<usize>,
    locals: Vec<String>,
    local_set: HashSet<String>,
    /// Names declared `nonlocal` (M4): upvalue bindings, never locals.
    nonlocals: HashSet<String>,
    /// Names declared `global` (M4): module bindings, never locals.
    global_set: HashSet<String>,
    /// Declaration span for each `nonlocal`/`global` name (E1004/E1005
    /// primary span; last declaration wins for redundant redeclarations).
    decl_spans: HashMap<String, Span>,
    param_count: usize,
    children: Vec<usize>,
    upvalues: Vec<String>,
    globals: Vec<String>,
}

impl<'a> FnInfo<'a> {
    fn decl_span(&self, name: &str) -> Span {
        self.decl_spans
            .get(name)
            .copied()
            .unwrap_or_else(|| Span::new(0, 0, 0))
    }

    fn into_scope(self) -> ResolvedScope {
        ResolvedScope {
            name: Some(self.name),
            locals: self.locals,
            globals: self.globals,
            upvalues: self.upvalues,
            parent: self.parent,
            children: self.children,
            param_count: self.param_count,
        }
    }
}

struct Analyser<'a> {
    diagnostics: Vec<Diagnostic>,
    functions: Vec<FnInfo<'a>>,
    module_globals: Vec<String>,
    module_global_set: HashSet<String>,
    /// Hoisted `def` names (module level).
    hoisted: HashSet<String>,
    /// Every module-level binding, order-insensitive (for free names in
    /// function bodies).
    all_bound: HashSet<String>,
    builtins: HashSet<String>,
    /// Module bindings seen so far in source order (for module-level loads).
    bound_now: HashSet<String>,
}

impl<'a> Analyser<'a> {
    fn report(&mut self, code: DiagnosticCode, name: &str, span: Span) {
        let detail = match code {
            DiagnosticCode::E1001 => format!("unresolved name `{name}`"),
            DiagnosticCode::E1002 => format!("duplicate parameter `{name}`"),
            DiagnosticCode::E1003 => {
                format!("local variable `{name}` referenced before assignment")
            }
            DiagnosticCode::E1004 => format!("no binding for nonlocal `{name}` found"),
            DiagnosticCode::E1005 => format!("name `{name}` is nonlocal and global"),
        };
        self.diagnostics.push(Diagnostic {
            code,
            message: format!("error[{code}]: {detail}"),
            span,
        });
    }

    /// Diagnose an unresolved load, if any. Does not mutate slot bookkeeping.
    fn check_load(&mut self, name: &str, span: Span, ctx: ResolveCtx) {
        match ctx {
            ResolveCtx::Module => {
                let visible = self.bound_now.contains(name)
                    || self.hoisted.contains(name)
                    || self.builtins.contains(name);
                if !visible {
                    self.report(DiagnosticCode::E1001, name, span);
                }
            }
            ResolveCtx::Function {
                local_set,
                global_set,
                bound,
                scope_idx,
            } => {
                if global_set.contains(name) {
                    // `global x`: bypass every enclosing scope, resolve as a
                    // module binding (order-insensitive, like free names).
                    let visible = self.all_bound.contains(name)
                        || self.hoisted.contains(name)
                        || self.builtins.contains(name);
                    if !visible {
                        self.report(DiagnosticCode::E1001, name, span);
                    }
                } else if local_set.contains(name) {
                    // Local: params are bound at entry; anything else needs a
                    // textual assignment before this use.
                    if !bound.contains(name) {
                        self.report(DiagnosticCode::E1003, name, span);
                    }
                } else if self.enclosing_binder(scope_idx, name).is_none() {
                    // Free name not captured by any enclosing function: the
                    // whole module is visible (order-insensitive).
                    let visible = self.all_bound.contains(name)
                        || self.hoisted.contains(name)
                        || self.builtins.contains(name);
                    if !visible {
                        self.report(DiagnosticCode::E1001, name, span);
                    }
                }
            }
        }
    }

    /// Record a name use. Bound locals are never globals; free names captured
    /// from an enclosing function are upvalues (propagating through
    /// intermediate scopes), the rest are globals.
    fn record_use(&mut self, name: &str, sink: Sink, ctx: ResolveCtx) {
        match ctx {
            ResolveCtx::Function {
                local_set,
                global_set,
                scope_idx,
                ..
            } => {
                if global_set.contains(name) {
                    self.push_global(sink, name);
                    return;
                }
                if local_set.contains(name) {
                    return;
                }
                if let Some(binder) = self.enclosing_binder(scope_idx, name) {
                    self.record_upvalue_through(name, scope_idx, binder);
                    return;
                }
                self.push_global(sink, name);
            }
            ResolveCtx::Module => self.push_global(sink, name),
        }
    }

    fn push_global(&mut self, sink: Sink, name: &str) {
        match sink {
            Sink::Module => {
                if self.module_global_set.insert(name.to_string()) {
                    self.module_globals.push(name.to_string());
                }
            }
            Sink::Function(i) => {
                if !self.functions[i].globals.iter().any(|n| n == name) {
                    self.functions[i].globals.push(name.to_string());
                }
            }
        }
    }

    fn record_module_global(&mut self, name: &str) {
        if self.module_global_set.insert(name.to_string()) {
            self.module_globals.push(name.to_string());
        }
    }

    /// Record `name` as an upvalue of `scope_idx` and of every function on
    /// the path up to (not including) `binder`, which holds it as a local.
    fn record_upvalue_through(&mut self, name: &str, scope_idx: usize, binder: usize) {
        let mut cur = Some(scope_idx);
        while let Some(i) = cur {
            if i == binder {
                break;
            }
            if !self.functions[i].upvalues.iter().any(|n| n == name) {
                self.functions[i].upvalues.push(name.to_string());
            }
            cur = self.functions[i].parent;
        }
    }

    /// The nearest enclosing function (strictly above `scope_idx`) that binds
    /// `name` as a local, if any.
    fn enclosing_binder(&self, scope_idx: usize, name: &str) -> Option<usize> {
        let mut cur = self.functions[scope_idx].parent;
        while let Some(i) = cur {
            if self.functions[i].local_set.contains(name) {
                return Some(i);
            }
            cur = self.functions[i].parent;
        }
        None
    }

    fn walk_module_stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::Assign { target, value, .. } => match target {
                AssignTarget::Name(name) => {
                    self.record_module_global(name);
                    self.walk_expr(value, Sink::Module, ResolveCtx::Module);
                    self.bound_now.insert(name.clone());
                }
                // `a[i] = x` at module level: `a` and `i` are loads (E1001 if
                // unbound), `x` is a value; subscripting binds no name.
                AssignTarget::Subscript { obj, index, .. } => {
                    self.walk_expr(obj, Sink::Module, ResolveCtx::Module);
                    self.walk_expr(index, Sink::Module, ResolveCtx::Module);
                    self.walk_expr(value, Sink::Module, ResolveCtx::Module);
                }
                // `a, b = ...` at module level: each target name is a global;
                // the value is a use. (Tuple targets never contain subscripts —
                // rejected at parse.)
                AssignTarget::Tuple { items, .. } => {
                    self.walk_expr(value, Sink::Module, ResolveCtx::Module);
                    for item in items {
                        for name in target_names(item) {
                            self.record_module_global(name);
                            self.bound_now.insert(name.to_string());
                        }
                    }
                }
            },
            Stmt::FunctionDef { name, .. } => {
                // Hoisted: no module bytecode; the name is a global bound at
                // load time (register_functions).
                self.record_module_global(name);
            }
            Stmt::ExprStmt { expr, .. } => self.walk_expr(expr, Sink::Module, ResolveCtx::Module),
            Stmt::Nonlocal { .. } => {
                // Unreachable: the parser rejects `nonlocal` at module level.
                unreachable!("nonlocal at module level is a parse error")
            }
            Stmt::Global { .. } => {
                // Module-level `global` is a no-op (mirroring Python).
            }
            Stmt::Return { value: Some(v), .. } => {
                self.walk_expr(v, Sink::Module, ResolveCtx::Module)
            }
            Stmt::Return { value: None, .. } => {}
            Stmt::If {
                cond,
                then_body,
                elifs,
                else_body,
                ..
            } => {
                self.walk_expr(cond, Sink::Module, ResolveCtx::Module);
                for b in then_body {
                    self.walk_module_stmt(b);
                }
                for (c, b) in elifs {
                    self.walk_expr(c, Sink::Module, ResolveCtx::Module);
                    for s in b {
                        self.walk_module_stmt(s);
                    }
                }
                if let Some(b) = else_body {
                    for s in b {
                        self.walk_module_stmt(s);
                    }
                }
            }
            Stmt::While { cond, body, .. } => {
                self.walk_expr(cond, Sink::Module, ResolveCtx::Module);
                for s in body {
                    self.walk_module_stmt(s);
                }
            }
            // Lowered input never contains `For`; handled defensively for
            // callers that skip lowering (mirrors the M1 resolver).
            Stmt::For {
                target,
                start,
                stop,
                step,
                body,
                ..
            } => {
                for name in target_names(target) {
                    self.record_module_global(name);
                    self.bound_now.insert(name.to_string());
                }
                self.walk_expr(start, Sink::Module, ResolveCtx::Module);
                self.walk_expr(stop, Sink::Module, ResolveCtx::Module);
                if let Some(s) = step {
                    self.walk_expr(s, Sink::Module, ResolveCtx::Module);
                }
                for s in body {
                    self.walk_module_stmt(s);
                }
            }
            // Lowered input never contains `ForIn`; handled defensively like
            // `For` for callers that skip lowering.
            Stmt::ForIn {
                target,
                iterable,
                body,
                ..
            } => {
                for name in target_names(target) {
                    self.record_module_global(name);
                    self.bound_now.insert(name.to_string());
                }
                self.walk_expr(iterable, Sink::Module, ResolveCtx::Module);
                for s in body {
                    self.walk_module_stmt(s);
                }
            }
        }
    }

    /// Resolve one function's body (post-order, so children resolved already),
    /// filling its globals/upvalues and reporting diagnostics.
    fn resolve_function(&mut self, scope_idx: usize) {
        // The declaration sets are HashSets with per-process random seeds, so
        // anything iterating them directly is nondeterministic. Validate in
        // source order (via each name's declaration span); the body walk below
        // keeps using the sets themselves.
        let nonlocal_order: Vec<String> = {
            let info = &self.functions[scope_idx];
            let mut v: Vec<String> = info.nonlocals.iter().cloned().collect();
            v.sort_by(|a, b| {
                let ka = info.decl_spans.get(a);
                let kb = info.decl_spans.get(b);
                (ka.map(|s| s.offset).unwrap_or(u32::MAX), a.as_str())
                    .cmp(&(kb.map(|s| s.offset).unwrap_or(u32::MAX), b.as_str()))
            });
            v
        };
        let global_order: Vec<String> = {
            let info = &self.functions[scope_idx];
            let mut v: Vec<String> = info.global_set.iter().cloned().collect();
            v.sort_by(|a, b| {
                let ka = info.decl_spans.get(a);
                let kb = info.decl_spans.get(b);
                (ka.map(|s| s.offset).unwrap_or(u32::MAX), a.as_str())
                    .cmp(&(kb.map(|s| s.offset).unwrap_or(u32::MAX), b.as_str()))
            });
            v
        };
        // Validate and apply this function's `nonlocal`/`global` declarations
        // before walking bodies, so loads/stores resolve correctly below.
        let nonlocals = self.functions[scope_idx].nonlocals.clone();
        let global_set = self.functions[scope_idx].global_set.clone();
        for name in &nonlocal_order {
            if global_set.contains(name) {
                // Diagnosed below as E1005 (nonlocal and global).
                continue;
            }
            if self.functions[scope_idx].local_set.contains(name) {
                // Local or parameter of the declaring function itself.
                self.report(
                    DiagnosticCode::E1004,
                    name,
                    self.functions[scope_idx].decl_span(name),
                );
            } else if let Some(binder) = self.enclosing_binder(scope_idx, name) {
                // Records the upvalue here and through every silent
                // intermediate, so the compiler can forward the descriptor.
                self.record_upvalue_through(name, scope_idx, binder);
            } else {
                // No enclosing function binds it (module bindings do not
                // satisfy `nonlocal`, mirroring Python).
                self.report(
                    DiagnosticCode::E1004,
                    name,
                    self.functions[scope_idx].decl_span(name),
                );
            }
        }
        for name in &global_order {
            if self.functions[scope_idx].local_set.contains(name) {
                // A parameter can't be reborn as a global.
                self.diagnostics.push(Diagnostic {
                    code: DiagnosticCode::E1005,
                    message: format!("error[E1005]: name `{name}` is parameter and global"),
                    span: self.functions[scope_idx].decl_span(name),
                });
            }
            if nonlocals.contains(name) {
                self.report(
                    DiagnosticCode::E1005,
                    name,
                    self.functions[scope_idx].decl_span(name),
                );
            }
        }

        let local_set = self.functions[scope_idx].local_set.clone();
        let param_count = self.functions[scope_idx].param_count;
        let mut bound: HashSet<String> = self.functions[scope_idx].locals[..param_count]
            .iter()
            .cloned()
            .collect();
        let sink = Sink::Function(scope_idx);
        match self.functions[scope_idx].body {
            FnBody::Stmts(stmts) => {
                for s in stmts {
                    self.walk_function_stmt(s, sink, &local_set, &global_set, &mut bound);
                }
            }
            FnBody::Expr(expr) => {
                let ctx = ResolveCtx::Function {
                    local_set: &local_set,
                    global_set: &global_set,
                    bound: &bound,
                    scope_idx,
                };
                self.walk_expr(expr, sink, ctx);
            }
        }
    }

    fn walk_function_stmt(
        &mut self,
        stmt: &'a Stmt,
        sink: Sink,
        local_set: &HashSet<String>,
        global_set: &HashSet<String>,
        bound: &mut HashSet<String>,
    ) {
        let scope_idx = match sink {
            Sink::Function(i) => i,
            Sink::Module => unreachable!("module walk is separate"),
        };
        match stmt {
            Stmt::Assign { target, value, .. } => {
                self.walk_expr(
                    value,
                    sink,
                    ResolveCtx::Function {
                        local_set,
                        global_set,
                        bound: &*bound,
                        scope_idx,
                    },
                );
                match target {
                    AssignTarget::Name(name) => {
                        // `bound` only gates E1003, which never applies to
                        // nonlocal/global targets (they are not locals), so
                        // inserting them too is harmless.
                        bound.insert(name.clone());
                        // A `global` store target must be recorded so the
                        // compiler can emit STORE_GLOBAL with a valid index
                        // (reads are recorded by `record_use`; a write-only
                        // global needs this). `nonlocal` targets are already
                        // recorded as upvalues in `resolve_function`.
                        if global_set.contains(name) {
                            self.push_global(sink, name);
                        }
                    }
                    // `a[i] = x`: `a` and `i` are loads (E1001/E1003 apply),
                    // `x` is a value; no name is bound.
                    AssignTarget::Subscript { obj, index, .. } => {
                        self.walk_expr(
                            obj,
                            sink,
                            ResolveCtx::Function {
                                local_set,
                                global_set,
                                bound: &*bound,
                                scope_idx,
                            },
                        );
                        self.walk_expr(
                            index,
                            sink,
                            ResolveCtx::Function {
                                local_set,
                                global_set,
                                bound: &*bound,
                                scope_idx,
                            },
                        );
                    }
                    // `a, b = ...`: each name binds after the value is walked
                    // (the RHS is evaluated first). Subscript items are
                    // rejected at parse.
                    AssignTarget::Tuple { items, .. } => {
                        for item in items {
                            let AssignTarget::Name(name) = item else {
                                unreachable!("tuple targets contain only names");
                            };
                            bound.insert(name.clone());
                            if global_set.contains(name) {
                                self.push_global(sink, name);
                            }
                        }
                    }
                }
            }
            Stmt::ExprStmt { expr, .. } => {
                self.walk_expr(
                    expr,
                    sink,
                    ResolveCtx::Function {
                        local_set,
                        global_set,
                        bound: &*bound,
                        scope_idx,
                    },
                );
            }
            Stmt::Return { value: Some(v), .. } => {
                self.walk_expr(
                    v,
                    sink,
                    ResolveCtx::Function {
                        local_set,
                        global_set,
                        bound: &*bound,
                        scope_idx,
                    },
                );
            }
            Stmt::Return { value: None, .. } => {}
            Stmt::Nonlocal { .. } | Stmt::Global { .. } => {
                // Declarations are applied up-front in `resolve_function`;
                // nothing to do while walking.
            }
            Stmt::FunctionDef { name, .. } => {
                // The name binds at this point (like an assignment); nested
                // functions' own analysis is separate.
                bound.insert(name.clone());
            }
            Stmt::If {
                cond,
                then_body,
                elifs,
                else_body,
                ..
            } => {
                self.walk_expr(
                    cond,
                    sink,
                    ResolveCtx::Function {
                        local_set,
                        global_set,
                        bound: &*bound,
                        scope_idx,
                    },
                );
                for b in then_body {
                    self.walk_function_stmt(b, sink, local_set, global_set, bound);
                }
                for (c, b) in elifs {
                    self.walk_expr(
                        c,
                        sink,
                        ResolveCtx::Function {
                            local_set,
                            global_set,
                            bound: &*bound,
                            scope_idx,
                        },
                    );
                    for s in b {
                        self.walk_function_stmt(s, sink, local_set, global_set, bound);
                    }
                }
                if let Some(b) = else_body {
                    for s in b {
                        self.walk_function_stmt(s, sink, local_set, global_set, bound);
                    }
                }
            }
            Stmt::While { cond, body, .. } => {
                self.walk_expr(
                    cond,
                    sink,
                    ResolveCtx::Function {
                        local_set,
                        global_set,
                        bound: &*bound,
                        scope_idx,
                    },
                );
                for s in body {
                    self.walk_function_stmt(s, sink, local_set, global_set, bound);
                }
            }
            Stmt::For {
                target,
                start,
                stop,
                step,
                body,
                ..
            } => {
                for e in [start, stop] {
                    self.walk_expr(
                        e,
                        sink,
                        ResolveCtx::Function {
                            local_set,
                            global_set,
                            bound: &*bound,
                            scope_idx,
                        },
                    );
                }
                if let Some(s) = step {
                    self.walk_expr(
                        s,
                        sink,
                        ResolveCtx::Function {
                            local_set,
                            global_set,
                            bound: &*bound,
                            scope_idx,
                        },
                    );
                }
                for s in body {
                    self.walk_function_stmt(s, sink, local_set, global_set, bound);
                }
                for name in target_names(target) {
                    if local_set.contains(name) {
                        // A store to a non-`local` (nonlocal/global) name never
                        // counts as a local assignment for E1003.
                        bound.insert(name.to_string());
                    }
                }
            }
            Stmt::ForIn {
                target,
                iterable,
                body,
                ..
            } => {
                self.walk_expr(
                    iterable,
                    sink,
                    ResolveCtx::Function {
                        local_set,
                        global_set,
                        bound: &*bound,
                        scope_idx,
                    },
                );
                for s in body {
                    self.walk_function_stmt(s, sink, local_set, global_set, bound);
                }
                for name in target_names(target) {
                    if local_set.contains(name) {
                        bound.insert(name.to_string());
                    }
                }
            }
        }
    }

    fn walk_expr(&mut self, expr: &'a Expr, sink: Sink, ctx: ResolveCtx) {
        match expr {
            Expr::Name { name, span } => {
                self.check_load(name, *span, ctx);
                self.record_use(name, sink, ctx);
            }
            Expr::Call { name, span, args } => {
                self.check_load(name, *span, ctx);
                self.record_use(name, sink, ctx);
                for a in args {
                    self.walk_expr(a, sink, ctx);
                }
            }
            Expr::Unary { expr, .. } => self.walk_expr(expr, sink, ctx),
            Expr::Binary { left, right, .. } => {
                self.walk_expr(left, sink, ctx);
                self.walk_expr(right, sink, ctx);
            }
            Expr::BoolOp { left, right, .. } => {
                self.walk_expr(left, sink, ctx);
                self.walk_expr(right, sink, ctx);
            }
            Expr::Compare { left, right, .. } => {
                self.walk_expr(left, sink, ctx);
                self.walk_expr(right, sink, ctx);
            }
            Expr::IfExp {
                cond, then, else_, ..
            } => {
                self.walk_expr(cond, sink, ctx);
                self.walk_expr(then, sink, ctx);
                self.walk_expr(else_, sink, ctx);
            }
            Expr::List { elements, .. } => {
                for el in elements {
                    self.walk_expr(el, sink, ctx);
                }
            }
            Expr::Tuple { elements, .. } => {
                for el in elements {
                    self.walk_expr(el, sink, ctx);
                }
            }
            Expr::Dict { entries, .. } => {
                for (k, v) in entries {
                    self.walk_expr(k, sink, ctx);
                    self.walk_expr(v, sink, ctx);
                }
            }
            Expr::Subscript { obj, index, .. } => {
                self.walk_expr(obj, sink, ctx);
                self.walk_expr(index, sink, ctx);
            }
            // A lambda's own body is its own function scope, resolved
            // separately by `resolve_function`.
            Expr::Lambda { .. } => {}
            Expr::Int(_) | Expr::Float(_) | Expr::Str(_) | Expr::Bool(_) | Expr::None_ => {}
        }
    }

    // -- function-tree build -------------------------------------------------

    /// Build the function tree under `parent`, appending child indices to
    /// `children` in source order (nested `def`s and `lambda`s interleaved as
    /// the compiler will encounter them).
    fn collect_children(
        &mut self,
        stmt: &'a Stmt,
        parent: Option<usize>,
        children: &mut Vec<usize>,
    ) {
        match stmt {
            Stmt::FunctionDef {
                name, params, body, ..
            } => {
                let idx = self.build_function(name.clone(), params, body, parent);
                children.push(idx);
                let mut body_children = Vec::new();
                for s in body {
                    self.collect_children(s, Some(idx), &mut body_children);
                }
                self.functions[idx].children = body_children;
            }
            Stmt::Assign { value, .. } => self.collect_expr_children(value, parent, children),
            Stmt::ExprStmt { expr, .. } => self.collect_expr_children(expr, parent, children),
            Stmt::Nonlocal { .. } | Stmt::Global { .. } => {}
            Stmt::Return { value: Some(v), .. } => self.collect_expr_children(v, parent, children),
            Stmt::Return { value: None, .. } => {}
            Stmt::If {
                cond,
                then_body,
                elifs,
                else_body,
                ..
            } => {
                self.collect_expr_children(cond, parent, children);
                for b in then_body {
                    self.collect_children(b, parent, children);
                }
                for (c, b) in elifs {
                    self.collect_expr_children(c, parent, children);
                    for s in b {
                        self.collect_children(s, parent, children);
                    }
                }
                if let Some(b) = else_body {
                    for s in b {
                        self.collect_children(s, parent, children);
                    }
                }
            }
            Stmt::While { cond, body, .. } => {
                self.collect_expr_children(cond, parent, children);
                for s in body {
                    self.collect_children(s, parent, children);
                }
            }
            Stmt::For {
                start,
                stop,
                step,
                body,
                ..
            } => {
                self.collect_expr_children(start, parent, children);
                self.collect_expr_children(stop, parent, children);
                if let Some(s) = step {
                    self.collect_expr_children(s, parent, children);
                }
                for s in body {
                    self.collect_children(s, parent, children);
                }
            }
            Stmt::ForIn { iterable, body, .. } => {
                self.collect_expr_children(iterable, parent, children);
                for s in body {
                    self.collect_children(s, parent, children);
                }
            }
        }
    }

    /// Find `lambda` expressions inside `expr` and build them as children of
    /// `parent`, in source order.
    fn collect_expr_children(
        &mut self,
        expr: &'a Expr,
        parent: Option<usize>,
        children: &mut Vec<usize>,
    ) {
        match expr {
            Expr::Lambda { params, body, .. } => {
                let idx = self.build_lambda(params, body, parent);
                children.push(idx);
                let mut body_children = Vec::new();
                self.collect_expr_children(body, Some(idx), &mut body_children);
                self.functions[idx].children = body_children;
            }
            Expr::Unary { expr, .. } => self.collect_expr_children(expr, parent, children),
            Expr::Binary { left, right, .. } | Expr::BoolOp { left, right, .. } => {
                self.collect_expr_children(left, parent, children);
                self.collect_expr_children(right, parent, children);
            }
            Expr::Compare { left, right, .. } => {
                self.collect_expr_children(left, parent, children);
                self.collect_expr_children(right, parent, children);
            }
            Expr::IfExp {
                cond, then, else_, ..
            } => {
                self.collect_expr_children(cond, parent, children);
                self.collect_expr_children(then, parent, children);
                self.collect_expr_children(else_, parent, children);
            }
            Expr::Call { args, .. } => {
                for a in args {
                    self.collect_expr_children(a, parent, children);
                }
            }
            Expr::List { elements, .. } => {
                for el in elements {
                    self.collect_expr_children(el, parent, children);
                }
            }
            Expr::Tuple { elements, .. } => {
                for el in elements {
                    self.collect_expr_children(el, parent, children);
                }
            }
            Expr::Dict { entries, .. } => {
                for (k, v) in entries {
                    self.collect_expr_children(k, parent, children);
                    self.collect_expr_children(v, parent, children);
                }
            }
            Expr::Subscript { obj, index, .. } => {
                self.collect_expr_children(obj, parent, children);
                self.collect_expr_children(index, parent, children);
            }
            Expr::Int(_)
            | Expr::Float(_)
            | Expr::Str(_)
            | Expr::Bool(_)
            | Expr::None_
            | Expr::Name { .. } => {}
        }
    }

    fn build_function(
        &mut self,
        name: String,
        params: &[(String, Span)],
        body: &'a [Stmt],
        parent: Option<usize>,
    ) -> usize {
        self.build_fn(name, FnBody::Stmts(body), params, parent)
    }

    fn build_lambda(
        &mut self,
        params: &[(String, Span)],
        body: &'a Expr,
        parent: Option<usize>,
    ) -> usize {
        self.build_fn("<lambda>".into(), FnBody::Expr(body), params, parent)
    }

    fn build_fn(
        &mut self,
        name: String,
        body: FnBody<'a>,
        params: &[(String, Span)],
        parent: Option<usize>,
    ) -> usize {
        let mut locals = Vec::new();
        let mut local_set = HashSet::new();
        for (p, pspan) in params {
            if local_set.insert(p.clone()) {
                locals.push(p.clone());
            } else {
                self.report(DiagnosticCode::E1002, p, *pspan);
            }
        }
        let param_count = locals.len();
        // `nonlocal`/`global` names are never locals: collect them before the
        // local pre-scan so assigned targets skip binding a slot.
        let mut nonlocals = HashSet::new();
        let mut global_set = HashSet::new();
        let mut decl_spans = HashMap::new();
        if let FnBody::Stmts(stmts) = body {
            collect_scope_declarations(stmts, &mut nonlocals, &mut global_set, &mut decl_spans);
            collect_bindings(stmts, &mut locals, &mut local_set, &nonlocals, &global_set);
        }
        let idx = self.functions.len();
        self.functions.push(FnInfo {
            name,
            body,
            parent,
            locals,
            local_set,
            nonlocals,
            global_set,
            decl_spans,
            param_count,
            children: Vec::new(),
            upvalues: Vec::new(),
            globals: Vec::new(),
        });
        idx
    }
}

/// Pre-collect the module's hoisted `def` names and every module binding,
/// recursing into suites (used by the order-insensitive function-free-name
/// rule). Mirrors `collect_bindings`, but at module granularity.
fn collect_module_bindings(
    stmts: &[Stmt],
    hoisted: &mut HashSet<String>,
    all_bound: &mut HashSet<String>,
) {
    for stmt in stmts {
        match stmt {
            Stmt::FunctionDef { name, .. } => {
                hoisted.insert(name.clone());
            }
            Stmt::Assign { target, .. } => {
                for name in target_names(target) {
                    all_bound.insert(name.to_string());
                }
            }
            Stmt::If {
                then_body,
                elifs,
                else_body,
                ..
            } => {
                for b in then_body {
                    collect_module_bindings(std::slice::from_ref(b), hoisted, all_bound);
                }
                for (_, b) in elifs {
                    collect_module_bindings(b, hoisted, all_bound);
                }
                if let Some(b) = else_body {
                    collect_module_bindings(b, hoisted, all_bound);
                }
            }
            Stmt::While { body, .. } => collect_module_bindings(body, hoisted, all_bound),
            Stmt::For { target, body, .. } => {
                for name in target_names(target) {
                    all_bound.insert(name.to_string());
                }
                collect_module_bindings(body, hoisted, all_bound);
            }
            Stmt::ForIn { target, body, .. } => {
                for name in target_names(target) {
                    all_bound.insert(name.to_string());
                }
                collect_module_bindings(body, hoisted, all_bound);
            }
            Stmt::ExprStmt { .. }
            | Stmt::Return { .. }
            | Stmt::Nonlocal { .. }
            | Stmt::Global { .. } => {}
        }
    }
}

/// Every name bound by a target pattern (recursively). Subscript targets bind
/// nothing (their obj/index are loads); tuple patterns bind each inner name.
fn target_names(target: &AssignTarget) -> Vec<&str> {
    match target {
        AssignTarget::Name(name) => vec![name.as_str()],
        AssignTarget::Subscript { .. } => vec![],
        AssignTarget::Tuple { items, .. } => items.iter().flat_map(target_names).collect(),
    }
}

/// Every scope declaration is collected before the local pre-scan so assigned
/// targets skip binding a slot.
fn collect_bindings(
    stmts: &[Stmt],
    locals: &mut Vec<String>,
    local_set: &mut HashSet<String>,
    nonlocals: &HashSet<String>,
    global_set: &HashSet<String>,
) {
    for stmt in stmts {
        match stmt {
            Stmt::Assign { target, .. } => {
                for name in target_names(target) {
                    if !nonlocals.contains(name)
                        && !global_set.contains(name)
                        && local_set.insert(name.to_string())
                    {
                        locals.push(name.to_string());
                    }
                }
            }
            Stmt::For { target, .. } | Stmt::ForIn { target, .. } => {
                for name in target_names(target) {
                    if !nonlocals.contains(name)
                        && !global_set.contains(name)
                        && local_set.insert(name.to_string())
                    {
                        locals.push(name.to_string());
                    }
                }
            }
            Stmt::FunctionDef { name, .. } => {
                if !nonlocals.contains(name)
                    && !global_set.contains(name)
                    && local_set.insert(name.clone())
                {
                    locals.push(name.clone());
                }
            }
            Stmt::If {
                then_body,
                elifs,
                else_body,
                ..
            } => {
                for b in then_body {
                    collect_bindings(
                        std::slice::from_ref(b),
                        locals,
                        local_set,
                        nonlocals,
                        global_set,
                    );
                }
                for (_, b) in elifs {
                    collect_bindings(b, locals, local_set, nonlocals, global_set);
                }
                if let Some(b) = else_body {
                    collect_bindings(b, locals, local_set, nonlocals, global_set);
                }
            }
            Stmt::While { body, .. } => {
                collect_bindings(body, locals, local_set, nonlocals, global_set)
            }
            Stmt::ExprStmt { .. }
            | Stmt::Return { .. }
            | Stmt::Nonlocal { .. }
            | Stmt::Global { .. } => {}
        }
    }
}

/// Pass 0 over a function body: collect the names declared `nonlocal` and
/// `global`, plus each declaration's span (for `E1004`/`E1005`). Recurses
/// into suites; nested function bodies are handled by their own `build_fn`.
fn collect_scope_declarations(
    stmts: &[Stmt],
    nonlocals: &mut HashSet<String>,
    global_set: &mut HashSet<String>,
    decl_spans: &mut HashMap<String, Span>,
) {
    for stmt in stmts {
        match stmt {
            Stmt::Nonlocal { names, span } => {
                for n in names {
                    nonlocals.insert(n.clone());
                    decl_spans.insert(n.clone(), *span);
                }
            }
            Stmt::Global { names, span } => {
                for n in names {
                    global_set.insert(n.clone());
                    decl_spans.insert(n.clone(), *span);
                }
            }
            Stmt::If {
                then_body,
                elifs,
                else_body,
                ..
            } => {
                for b in then_body {
                    collect_scope_declarations(
                        std::slice::from_ref(b),
                        nonlocals,
                        global_set,
                        decl_spans,
                    );
                }
                for (_, b) in elifs {
                    collect_scope_declarations(b, nonlocals, global_set, decl_spans);
                }
                if let Some(b) = else_body {
                    collect_scope_declarations(b, nonlocals, global_set, decl_spans);
                }
            }
            Stmt::While { body, .. } => {
                collect_scope_declarations(body, nonlocals, global_set, decl_spans);
            }
            Stmt::For { body, .. } => {
                collect_scope_declarations(body, nonlocals, global_set, decl_spans);
            }
            Stmt::ForIn { body, .. } => {
                collect_scope_declarations(body, nonlocals, global_set, decl_spans);
            }
            Stmt::Assign { .. }
            | Stmt::ExprStmt { .. }
            | Stmt::Return { .. }
            | Stmt::FunctionDef { .. } => {}
        }
    }
}
