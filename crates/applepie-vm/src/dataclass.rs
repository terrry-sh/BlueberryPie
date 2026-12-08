//! Construct dataclass metadata and generate initializers after resolving the
//! base class objects in the defining namespace.

use applepie_bytecode::{
    CallArgKind, CallSite, CodeObject, Constant, DataclassField, DataclassFlags, Instruction,
    Opcode, ParamKind, ParamSignature,
};
use applepie_token::Span;
use indexmap::IndexMap;
use std::rc::Rc;

use super::{Builtin, DataclassMethod, GcRef, KeyRep, Object, Value, Vm, VmError, VmErrorKind};

impl Vm {
    pub(super) fn make_dataclass(
        &mut self,
        name: u32,
        base_count: u8,
        flags: DataclassFlags,
        span: Span,
    ) -> Result<(), VmError> {
        let fields = self.pop_dataclass_map();
        let mut attrs = self.pop_dataclass_map();
        let mut bases = Vec::with_capacity(usize::from(base_count));
        for value in self.pop_args(base_count) {
            match value {
                Value::Obj(base) if matches!(self.heap.get(base), Object::Class { .. }) => {
                    bases.push(base);
                }
                _ => {
                    return Err(VmError {
                        kind: VmErrorKind::TypeError {
                            message: "class base must be a class".into(),
                        },
                        span,
                    });
                }
            }
        }
        let mut schema = IndexMap::new();
        let mut inherited_slots = Vec::new();
        for base in bases.iter().rev() {
            let Object::Class {
                dataclass_schema,
                dataclass_flags,
                ..
            } = self.heap.get(*base)
            else {
                unreachable!("checked dataclass base");
            };
            for field in dataclass_schema {
                schema.insert(field.name.clone(), field.clone());
                if !field.init_var && dataclass_flags.is_some_and(|flags| flags.slots) {
                    inherited_slots.push(field.name.clone());
                }
            }
        }
        let mut own_fields = Vec::new();
        for (name, bits) in fields {
            let Value::Int(bits) = bits else {
                unreachable!("dataclass field flags");
            };
            let mut field = DataclassField::from_flags(name.clone(), bits);
            if field.inherit_default && !field.default && !field.factory {
                field.default = self.dataclass_attribute(&attrs, &bases, &name).is_some();
            }
            if !field.init_var && !inherited_slots.contains(&name) {
                own_fields.push(name.clone());
            }
            schema.insert(name, field);
        }
        let schema: Vec<_> = schema.into_values().collect();
        if flags.init && !attrs.contains_key("__init__") {
            let post_init = self
                .dataclass_attribute(&attrs, &bases, "__post_init__")
                .is_some();
            let init =
                self.dataclass_initializer(&attrs, &bases, &schema, post_init, flags.slots, span)?;
            attrs.insert("__init__".into(), init);
        }
        for (name, method, enabled) in [
            ("__repr__", DataclassMethod::Repr, flags.repr),
            ("__eq__", DataclassMethod::Eq, flags.eq),
            ("__ne__", DataclassMethod::Ne, flags.eq),
            ("__lt__", DataclassMethod::Lt, flags.order),
            ("__le__", DataclassMethod::Le, flags.order),
            ("__gt__", DataclassMethod::Gt, flags.order),
            ("__ge__", DataclassMethod::Ge, flags.order),
            (
                "__hash__",
                DataclassMethod::Hash,
                flags.unsafe_hash || (flags.eq && flags.frozen),
            ),
            ("__setattr__", DataclassMethod::FrozenSetAttr, flags.frozen),
        ] {
            if enabled {
                attrs
                    .entry(name.into())
                    .or_insert(Value::Builtin(Builtin::Dataclass(method)));
            }
        }
        if flags.eq && !flags.frozen && !flags.unsafe_hash {
            attrs.entry("__hash__".into()).or_insert(Value::None_);
        }
        if flags.match_args && !attrs.contains_key("__match_args__") {
            let matched = schema
                .iter()
                .filter(|field| field.init && !field.kw_only)
                .map(|field| field.name.clone());
            attrs.insert("__match_args__".into(), self.dataclass_name_tuple(matched));
        }
        if flags.slots {
            attrs.insert("__slots__".into(), self.dataclass_name_tuple(own_fields));
        }
        let fields = schema
            .iter()
            .filter(|field| !field.init_var)
            .map(|field| field.name.clone())
            .collect();
        let name = self.cur_code().globals[name as usize].clone();
        let class = self.heap.alloc_object(Object::Class {
            name,
            bases,
            attrs,
            typed_dict: false,
            named_tuple_fields: None,
            enum_class: false,
            protocol: None,
            dataclass_fields: Some(fields),
            dataclass_flags: Some(flags),
            dataclass_schema: schema,
        });
        self.stack.push(Value::Obj(class));
        if self.heap.should_collect() {
            self.collect_garbage();
        }
        Ok(())
    }

    fn pop_dataclass_map(&mut self) -> IndexMap<String, Value> {
        let Value::Obj(reference) = self.pop() else {
            unreachable!("dataclass construction metadata");
        };
        let Object::Dict(entries) = self.heap.get(reference) else {
            unreachable!("dataclass construction metadata");
        };
        entries
            .iter()
            .map(|(key, value)| {
                let KeyRep::Str(name) = key else {
                    unreachable!("dataclass member name");
                };
                (name.clone(), value.clone())
            })
            .collect()
    }

    fn dataclass_attribute(
        &self,
        attrs: &IndexMap<String, Value>,
        bases: &[GcRef],
        name: &str,
    ) -> Option<Value> {
        attrs
            .get(name)
            .cloned()
            .or_else(|| bases.iter().find_map(|base| self.class_attr(*base, name)))
    }

    fn dataclass_name_tuple(&mut self, names: impl IntoIterator<Item = String>) -> Value {
        let names = names
            .into_iter()
            .map(|name| Value::Obj(self.heap.alloc_string(name)))
            .collect();
        Value::Obj(self.heap.alloc_object(Object::Tuple(names)))
    }

    /// Build a regular checked callable so factories and post-init hooks use
    /// ordinary VM frames, exception unwinding, and GC roots.
    fn dataclass_initializer(
        &mut self,
        attrs: &IndexMap<String, Value>,
        bases: &[GcRef],
        fields: &[DataclassField],
        post_init: bool,
        slots: bool,
        span: Span,
    ) -> Result<Value, VmError> {
        let parameters: Vec<_> = fields
            .iter()
            .filter(|field| field.init && !field.kw_only)
            .chain(fields.iter().filter(|field| field.init && field.kw_only))
            .collect();
        if parameters.len() >= 256 {
            return Err(VmError {
                kind: VmErrorKind::TypeError {
                    message: "dataclass initializer exceeds the local binding limit".into(),
                },
                span,
            });
        }
        let mut code = CodeObject {
            name: "__init__".into(),
            param_count: parameters.len() + 1,
            signature: Some(vec![ParamSignature {
                name: "self".into(),
                kind: ParamKind::PositionalOrKeyword,
                has_default: false,
            }]),
            local_count: parameters.len() + 1,
            locals: vec!["self".into()],
            globals: vec!["__class__".into(), "__post_init__".into()],
            upvalues: vec![],
            constants: vec![Constant::None_],
            calls: vec![],
            nested: vec![],
            instructions: vec![],
        };
        let mut defaults = Vec::with_capacity(parameters.len() + 1);
        defaults.push(None);
        for field in &parameters {
            code.locals.push(field.name.clone());
            code.signature.as_mut().unwrap().push(ParamSignature {
                name: field.name.clone(),
                kind: if field.kw_only {
                    ParamKind::KeywordOnly
                } else {
                    ParamKind::PositionalOrKeyword
                },
                has_default: field.default || field.factory,
            });
            let default = if field.factory {
                Some(Value::Unbound)
            } else if field.default {
                Some(
                    self.dataclass_attribute(attrs, bases, &field.name)
                        .ok_or_else(|| VmError {
                            kind: VmErrorKind::AttributeError {
                                message: format!(
                                    "missing default for dataclass field '{}'",
                                    field.name
                                ),
                            },
                            span,
                        })?,
                )
            } else {
                None
            };
            defaults.push(default);
        }
        for field in fields {
            let slot = code
                .locals
                .iter()
                .position(|name| name == &field.name)
                .map(|index| index as u8);
            if field.factory {
                let jump = if let Some(slot) = slot {
                    let at = code.instructions.len();
                    code.instructions.push(Instruction {
                        opcode: Opcode::JumpIfLocalBound(slot, 0),
                        span,
                    });
                    Some(at)
                } else {
                    None
                };
                let index = code.globals.len() as u32;
                code.globals.push(DataclassField::factory_name(&field.name));
                for opcode in [
                    Opcode::LoadFast(0),
                    Opcode::LoadAttr(0),
                    Opcode::LoadAttr(index),
                    Opcode::CallChecked(code.calls.len() as u32),
                ] {
                    code.instructions.push(Instruction { opcode, span });
                }
                code.calls.push(CallSite { args: vec![] });
                if let Some(slot) = slot {
                    code.instructions.push(Instruction {
                        opcode: Opcode::StoreFast(slot),
                        span,
                    });
                    let target = code.instructions.len() as i32;
                    code.instructions[jump.unwrap()].opcode =
                        Opcode::JumpIfLocalBound(slot, target);
                }
            }
            if field.init_var {
                continue;
            }
            if let Some(slot) = slot {
                code.instructions.push(Instruction {
                    opcode: Opcode::LoadFast(slot),
                    span,
                });
            } else if !field.factory {
                if !slots || !field.default {
                    continue;
                }
                let index = code.globals.len() as u32;
                code.globals.push(field.name.clone());
                for opcode in [
                    Opcode::LoadFast(0),
                    Opcode::LoadAttr(0),
                    Opcode::LoadAttr(index),
                ] {
                    code.instructions.push(Instruction { opcode, span });
                }
            }
            let index = code.globals.len() as u32;
            code.globals.push(field.name.clone());
            for opcode in [Opcode::LoadFast(0), Opcode::InitializeAttr(index)] {
                code.instructions.push(Instruction { opcode, span });
            }
        }
        if post_init {
            code.instructions.push(Instruction {
                opcode: Opcode::LoadFast(0),
                span,
            });
            code.instructions.push(Instruction {
                opcode: Opcode::LoadAttr(1),
                span,
            });
            let mut args = vec![];
            for field in fields.iter().filter(|field| field.init_var && field.init) {
                let slot = code
                    .locals
                    .iter()
                    .position(|name| name == &field.name)
                    .unwrap() as u8;
                code.instructions.push(Instruction {
                    opcode: Opcode::LoadFast(slot),
                    span,
                });
                args.push(CallArgKind::Positional);
            }
            code.instructions.push(Instruction {
                opcode: Opcode::CallChecked(code.calls.len() as u32),
                span,
            });
            code.calls.push(CallSite { args });
            code.instructions.push(Instruction {
                opcode: Opcode::PopTop,
                span,
            });
        }
        code.instructions.push(Instruction {
            opcode: Opcode::LoadConst(0),
            span,
        });
        code.instructions.push(Instruction {
            opcode: Opcode::ReturnValue,
            span,
        });
        Ok(Value::Obj(self.heap.alloc_object(Object::Closure {
            code: Rc::new(code),
            defaults,
            upvalues: Vec::new(),
            namespace: self.frames.last().unwrap().namespace,
        })))
    }
}
