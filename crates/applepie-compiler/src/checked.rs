//! Bytecode generation directly from the admitted checker tree. Scope IDs are
//! keyed by source offsets, so child lookup cannot drift with traversal order.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use applepie_ast::CmpOp as RuntimeCmp;
use applepie_bytecode::{
    CallArgKind, CallSite, CodeObject, Constant, DataclassField, DataclassFlags, DictMethod,
    Instruction, Opcode, ParamKind, ParamSignature, Program, SetMethod, Upvalue, UpvalueKind,
};
use applepie_checker::ast::{self as ast, CallArg, Expr, LoopTarget, Stmt};
use applepie_checker::execution::{BindingPlan, ExecutionInput, Storage, COMP_ITER, COMP_RESULT};
use applepie_token::Span;

use crate::{CompileError, MAX_EXPR_DEPTH};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unsupported {
    pub feature: &'static str,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckedCompileError {
    Unsupported(Unsupported),
    Compile(CompileError),
}

fn unsupported(feature: &'static str, span: Span) -> CheckedCompileError {
    CheckedCompileError::Unsupported(Unsupported { feature, span })
}

fn width(len: usize, span: Span) -> Result<u8, CheckedCompileError> {
    u8::try_from(len).map_err(|_| unsupported("container, call, or unpack arity over 255", span))
}

fn set_method(name: &str) -> Option<SetMethod> {
    Some(match name {
        "add" => SetMethod::Add,
        "discard" => SetMethod::Discard,
        "remove" => SetMethod::Remove,
        "pop" => SetMethod::Pop,
        "clear" => SetMethod::Clear,
        "copy" => SetMethod::Copy,
        "update" => SetMethod::Update,
        "intersection_update" => SetMethod::IntersectionUpdate,
        "difference_update" => SetMethod::DifferenceUpdate,
        "symmetric_difference_update" => SetMethod::SymmetricDifferenceUpdate,
        "union" => SetMethod::Union,
        "intersection" => SetMethod::Intersection,
        "difference" => SetMethod::Difference,
        "symmetric_difference" => SetMethod::SymmetricDifference,
        "issubset" => SetMethod::IsSubset,
        "issuperset" => SetMethod::IsSuperset,
        "isdisjoint" => SetMethod::IsDisjoint,
        _ => return None,
    })
}

fn is_classvar(annotation: &ast::TypeExpr, import_names: &HashMap<String, String>) -> bool {
    match annotation {
        ast::TypeExpr::Subscript { obj, .. } => match obj.as_ref() {
            ast::TypeExpr::Name { name, .. }
                if import_names.get(name).map_or(name.as_str(), String::as_str) == "ClassVar" =>
            {
                true
            }
            ast::TypeExpr::Name { name, .. } if name == "Final" => false,
            _ => false,
        },
        _ => false,
    }
}

fn is_kw_only_marker(annotation: &ast::TypeExpr, import_names: &HashMap<String, String>) -> bool {
    matches!(
        annotation,
        ast::TypeExpr::Name { name, .. }
            if import_names.get(name).map_or(name.as_str(), String::as_str) == "KW_ONLY"
    )
}

fn is_initvar(annotation: &ast::TypeExpr, imports: &HashMap<String, String>) -> bool {
    matches!(annotation, ast::TypeExpr::Subscript { obj, .. }
        if matches!(obj.as_ref(), ast::TypeExpr::Name { name, .. }
            if imports.get(name).map_or(name.as_str(), String::as_str) == "InitVar"))
}

fn augmented_opcode(op: ast::BinOp) -> Opcode {
    match op {
        ast::BinOp::Add => Opcode::InPlaceAdd,
        ast::BinOp::Sub => Opcode::InPlaceSetSub,
        ast::BinOp::BitOr => Opcode::InPlaceSetOr,
        ast::BinOp::BitAnd => Opcode::InPlaceSetAnd,
        ast::BinOp::BitXor => Opcode::InPlaceSetXor,
        _ => binary_opcode(op),
    }
}

fn binary_opcode(op: ast::BinOp) -> Opcode {
    match op {
        ast::BinOp::Add => Opcode::BinaryAdd,
        ast::BinOp::Sub => Opcode::BinarySub,
        ast::BinOp::Mul => Opcode::BinaryMul,
        ast::BinOp::Div => Opcode::BinaryDiv,
        ast::BinOp::Mod => Opcode::BinaryMod,
        ast::BinOp::BitOr => Opcode::BinaryBitOr,
        ast::BinOp::BitAnd => Opcode::BinaryBitAnd,
        ast::BinOp::BitXor => Opcode::BinaryBitXor,
    }
}

#[derive(Clone, Copy)]
enum Jump {
    Always,
    False,
    True,
    ForNext,
    Except,
    Finally,
    Transfer,
    With,
}

enum ComprehensionResult<'a> {
    List(&'a Expr),
    Dict(&'a Expr, &'a Expr),
    Set(&'a Expr),
}

#[derive(Clone, Copy)]
struct LoopContext {
    continue_at: usize,
    break_at: usize,
    has_iterator: bool,
}

struct Emitter<'a> {
    plan: &'a BindingPlan,
    types: &'a applepie_checker::TypeMap,
    input: Option<&'a ExecutionInput<'a>>,
    scope_id: usize,
    globals: Vec<String>,
    constants: Vec<Constant>,
    calls: Vec<CallSite>,
    instructions: Vec<Instruction>,
    nested: Vec<Rc<CodeObject>>,
    labels: HashMap<usize, usize>,
    patches: Vec<(usize, usize, Jump)>,
    next_label: usize,
    loops: Vec<LoopContext>,
    span: Span,
    depth: usize,
    emitting: bool,
    class_locals: HashSet<String>,
    import_names: HashMap<String, String>,
    typed_dict_names: HashSet<String>,
    handler_depth: usize,
    finally_depth: usize,
}

impl<'a> Emitter<'a> {
    fn new(plan: &'a BindingPlan, types: &'a applepie_checker::TypeMap, scope_id: usize) -> Self {
        Self {
            plan,
            types,
            input: None,
            scope_id,
            globals: plan.scopes[scope_id].globals.clone(),
            constants: Vec::new(),
            instructions: Vec::new(),
            nested: Vec::new(),
            calls: Vec::new(),
            labels: HashMap::new(),
            patches: Vec::new(),
            next_label: 0,
            loops: Vec::new(),
            span: plan.scopes[scope_id].span.unwrap_or(Span::new(1, 1, 0)),
            depth: 0,
            emitting: true,
            class_locals: HashSet::new(),
            import_names: HashMap::new(),
            typed_dict_names: HashSet::new(),
            handler_depth: 0,
            finally_depth: 0,
        }
    }

    fn emit(&mut self, opcode: Opcode) {
        if self.emitting {
            self.instructions.push(Instruction {
                opcode,
                span: self.span,
            });
        }
    }

    fn constant(&mut self, value: Constant) {
        let index = match self.constants.iter().position(|old| old == &value) {
            Some(index) => index,
            None => {
                let index = self.constants.len();
                self.constants.push(value);
                index
            }
        };
        self.emit(Opcode::LoadConst(index as u32));
    }

    fn label(&mut self) -> usize {
        let label = self.next_label;
        self.next_label += 1;
        label
    }
    fn mark(&mut self, label: usize) {
        self.labels.insert(label, self.instructions.len());
    }
    fn jump(&mut self, kind: Jump, label: usize) {
        if !self.emitting {
            return;
        }
        let at = self.instructions.len();
        self.emit(match kind {
            Jump::Always => Opcode::Jump(0),
            Jump::False => Opcode::JumpIfFalse(0),
            Jump::True => Opcode::JumpIfTrue(0),
            Jump::ForNext => Opcode::ForIter(0),
            Jump::Except => Opcode::SetupExcept(0),
            Jump::Finally => Opcode::SetupFinally(0),
            Jump::Transfer => Opcode::TransferJump(0),
            Jump::With => Opcode::SetupWith(0),
        });
        self.patches.push((at, label, kind));
    }

    fn finish(mut self) -> Result<CodeObject, CheckedCompileError> {
        // Index operands below are u32, and branch addresses are signed i32.
        // Reject an oversized table/stream before it can become a Program.
        if [
            self.constants.len(),
            self.calls.len(),
            self.nested.len(),
            self.globals.len(),
        ]
        .iter()
        .any(|length| u32::try_from(*length).is_err())
            || i32::try_from(self.instructions.len()).is_err()
        {
            return Err(CheckedCompileError::Compile(CompileError::BytecodeLimit {
                span: self.span,
            }));
        }
        for (at, label, kind) in self.patches {
            let target = *self
                .labels
                .get(&label)
                .expect("checked compiler jump label missing");
            let target = i32::try_from(target).map_err(|_| {
                CheckedCompileError::Compile(CompileError::BytecodeLimit {
                    span: self.instructions[at].span,
                })
            })?;
            self.instructions[at].opcode = match kind {
                Jump::Always => Opcode::Jump(target),
                Jump::False => Opcode::JumpIfFalse(target),
                Jump::True => Opcode::JumpIfTrue(target),
                Jump::ForNext => Opcode::ForIter(target),
                Jump::Except => Opcode::SetupExcept(target),
                Jump::Finally => Opcode::SetupFinally(target),
                Jump::Transfer => Opcode::TransferJump(target),
                Jump::With => Opcode::SetupWith(target),
            };
        }
        let scope = &self.plan.scopes[self.scope_id];
        let upvalues = if let Some(parent_id) = scope.parent {
            let parent = &self.plan.scopes[parent_id];
            scope
                .upvalues
                .iter()
                .map(|name| {
                    let kind =
                        if let Some(index) = parent.locals.iter().position(|entry| entry == name) {
                            UpvalueKind::Local(index as u8)
                        } else {
                            let index = parent
                                .upvalues
                                .iter()
                                .position(|entry| entry == name)
                                .expect("captured binding absent from parent plan");
                            UpvalueKind::Upvalue(index as u8)
                        };
                    Upvalue {
                        name: name.clone(),
                        kind,
                    }
                })
                .collect()
        } else {
            Vec::new()
        };
        Ok(CodeObject {
            name: scope.name.clone(),
            param_count: scope.params.len(),
            signature: scope.signature.as_ref().map(|params| {
                params
                    .iter()
                    .map(|param| ParamSignature {
                        name: param.name.clone(),
                        has_default: param.has_default,
                        kind: match param.kind {
                            ast::ParamKind::PositionalOnly => ParamKind::PositionalOnly,
                            ast::ParamKind::PositionalOrKeyword => ParamKind::PositionalOrKeyword,
                            ast::ParamKind::VarPositional => ParamKind::VarPositional,
                            ast::ParamKind::KeywordOnly => ParamKind::KeywordOnly,
                            ast::ParamKind::VarKeyword => ParamKind::VarKeyword,
                        },
                    })
                    .collect()
            }),
            local_count: scope.locals.len(),
            locals: scope.locals.clone(),
            globals: self.globals,
            upvalues,
            constants: self.constants,
            calls: self.calls,
            nested: self.nested,
            instructions: self.instructions,
        })
    }

    fn access(&mut self, name: &str, store: bool) {
        let scope = &self.plan.scopes[self.scope_id];
        self.emit(match (scope.storage[name], store) {
            (Storage::Local(slot), true) => Opcode::StoreFast(slot),
            (Storage::Local(slot), false) => Opcode::LoadFast(slot),
            (Storage::Upvalue(slot), true) => Opcode::StoreUpvalue(slot),
            (Storage::Upvalue(slot), false) => Opcode::GetUpvalue(slot),
            (Storage::Global(slot), true) => Opcode::StoreGlobal(slot),
            (Storage::Global(slot), false) => Opcode::LoadGlobal(slot),
        });
    }

    fn name_index(&mut self, name: &str) -> u32 {
        if let Some(index) = self.globals.iter().position(|entry| entry == name) {
            return index as u32;
        }
        let index = self.globals.len() as u32;
        self.globals.push(name.to_owned());
        index
    }

    fn child(&mut self, offset: u32, body: ChildBody<'_>) -> Result<u32, CheckedCompileError> {
        let child_id = *self.plan.scopes[self.scope_id]
            .children
            .get(&offset)
            .expect("checked child missing from binding plan");
        let mut child = Self::new(self.plan, self.types, child_id);
        child.input = self.input;
        child.emitting = self.emitting;
        child.import_names = self.import_names.clone();
        child.typed_dict_names = self.typed_dict_names.clone();
        match body {
            ChildBody::Stmts(stmts) => child.stmts(stmts)?,
            ChildBody::Expr(expr) => {
                child.expr(expr)?;
                child.emit(Opcode::ReturnValue);
            }
        }
        let index = self.nested.len() as u32;
        self.nested.push(Rc::new(child.finish()?));
        Ok(index)
    }

    fn stmts(&mut self, stmts: &[Stmt]) -> Result<(), CheckedCompileError> {
        for stmt in stmts {
            self.stmt(stmt)?;
        }
        Ok(())
    }

    fn stmt(&mut self, stmt: &Stmt) -> Result<(), CheckedCompileError> {
        self.span = stmt_span(stmt);
        match stmt {
            Stmt::AnnotatedAssign { target, value, .. } => {
                if let Some(value) = value {
                    self.expr(value)?;
                    self.access(target, true);
                }
            }
            Stmt::Assign {
                target,
                value,
                span,
            } => {
                if !self.types.is_implicit_alias(*span) {
                    self.expr(value)?;
                    self.access(target, true);
                }
            }
            Stmt::ChainAssign { targets, value, .. } => {
                self.expr(value)?;
                for (index, (name, _)) in targets.iter().rev().enumerate() {
                    if index + 1 < targets.len() {
                        self.emit(Opcode::DupTop);
                    }
                    self.access(name, true);
                }
            }
            Stmt::PatternAssign { target, value, .. } => {
                self.expr(value)?;
                self.pattern(target)?;
            }
            Stmt::SubscriptAssign {
                obj, index, value, ..
            } => {
                if let Expr::Slice {
                    start,
                    stop,
                    step,
                    span,
                } = index
                {
                    self.expr(value)?;
                    self.expr(obj)?;
                    self.slice_bounds(start, stop, step)?;
                    self.span = *span;
                    self.emit(Opcode::StoreSlice);
                } else {
                    self.expr(value)?;
                    self.expr(obj)?;
                    self.expr(index)?;
                    self.span = stmt_span(stmt);
                    self.emit(Opcode::StoreSubscriptValueFirst);
                }
            }
            Stmt::AugTargetAssign {
                target,
                op,
                value,
                span,
            } => {
                let store = match target {
                    Expr::Attribute { obj, name, .. } => {
                        self.expr(obj)?;
                        self.span = *span;
                        self.emit(Opcode::DupTop);
                        let index = self.name_index(name);
                        self.emit(Opcode::LoadAttr(index));
                        Opcode::StoreAttr(index)
                    }
                    Expr::Subscript { obj, index, .. }
                        if !matches!(index.as_ref(), Expr::Slice { .. }) =>
                    {
                        self.expr(obj)?;
                        self.expr(index)?;
                        self.span = *span;
                        self.emit(Opcode::LoadSubscriptKeep);
                        Opcode::StoreSubscript
                    }
                    _ => return Err(unsupported("augmented assignment target", *span)),
                };
                self.expr(value)?;
                self.span = *span;
                self.emit(augmented_opcode(*op));
                if matches!(store, Opcode::StoreAttr(_)) {
                    self.emit(Opcode::SwapTop);
                }
                self.emit(store);
            }
            Stmt::AugAssign {
                target,
                op,
                value,
                span,
            } => {
                self.access(target, false);
                self.expr(value)?;
                self.span = *span;
                self.emit(augmented_opcode(*op));
                self.access(target, true);
            }
            Stmt::UnpackAssign {
                targets,
                value,
                span,
            } => {
                let count = width(targets.len(), *span)?;
                self.expr(value)?;
                self.emit(Opcode::UnpackSequence(count));
                for (name, _) in targets {
                    self.access(name, true);
                }
            }
            Stmt::ExprStmt { expr, .. } => {
                self.expr(expr)?;
                self.emit(Opcode::PopTop);
            }
            Stmt::Return { value, .. } => {
                if let Some(value) = value {
                    self.expr(value)?;
                } else {
                    self.constant(Constant::None_);
                }
                self.emit(Opcode::ReturnValue);
            }
            Stmt::If {
                cond,
                then_body,
                elifs,
                else_body,
                ..
            } => {
                let end = self.label();
                let mut previous_fail = None;
                for (cond, body) in
                    std::iter::once((cond, then_body)).chain(elifs.iter().map(|(c, b)| (c, b)))
                {
                    if let Some(fail) = previous_fail {
                        self.mark(fail);
                        self.emit(Opcode::PopTop);
                    }
                    self.expr(cond)?;
                    let fail = self.label();
                    self.jump(Jump::False, fail);
                    self.emit(Opcode::PopTop);
                    self.stmts(body)?;
                    self.jump(Jump::Always, end);
                    previous_fail = Some(fail);
                }
                if let Some(fail) = previous_fail {
                    self.mark(fail);
                    self.emit(Opcode::PopTop);
                }
                if let Some(body) = else_body {
                    self.stmts(body)?;
                }
                self.mark(end);
            }
            Stmt::While {
                cond,
                body,
                else_body,
                ..
            } => {
                let start = self.label();
                let exhausted = self.label();
                let end = self.label();
                self.mark(start);
                self.expr(cond)?;
                self.jump(Jump::False, exhausted);
                self.emit(Opcode::PopTop);
                self.loops.push(LoopContext {
                    continue_at: start,
                    break_at: end,
                    has_iterator: false,
                });
                self.stmts(body)?;
                self.loops.pop();
                self.jump(Jump::Always, start);
                self.mark(exhausted);
                self.emit(Opcode::PopTop);
                if let Some(body) = else_body {
                    self.stmts(body)?;
                }
                self.mark(end);
            }
            Stmt::For {
                target,
                iterable,
                body,
                else_body,
                ..
            } => {
                use applepie_checker::Type;
                let ty = self.types.type_at(iterable.span().offset).map(|(_, ty)| ty);
                if !matches!(
                    ty,
                    Some(
                        Type::List(_)
                            | Type::Tuple(_)
                            | Type::VarTuple(_)
                            | Type::Dict(_, _)
                            | Type::Set(_)
                            | Type::Str
                            | Type::Class { .. }
                    )
                ) {
                    return Err(unsupported("iteration over this type", iterable.span()));
                }
                self.expr(iterable)?;
                self.emit(Opcode::GetIter);
                let start = self.label();
                let exhausted = self.label();
                let end = self.label();
                self.mark(start);
                self.jump(Jump::ForNext, exhausted);
                self.loop_target(target)?;
                self.loops.push(LoopContext {
                    continue_at: start,
                    break_at: end,
                    has_iterator: true,
                });
                self.stmts(body)?;
                self.loops.pop();
                self.jump(Jump::Always, start);
                self.mark(exhausted);
                if let Some(body) = else_body {
                    self.stmts(body)?;
                }
                self.mark(end);
            }
            Stmt::Break { span } => {
                let context = *self
                    .loops
                    .last()
                    .ok_or_else(|| unsupported("break outside a loop", *span))?;
                if context.has_iterator {
                    self.emit(Opcode::PopTop);
                }
                self.jump(Jump::Transfer, context.break_at);
            }
            Stmt::Continue { span } => {
                let context = *self
                    .loops
                    .last()
                    .ok_or_else(|| unsupported("continue outside a loop", *span))?;
                self.jump(Jump::Transfer, context.continue_at);
            }
            Stmt::FunctionDef {
                name,
                decorators,
                params,
                body,
                span,
                ..
            } => {
                if !decorators.is_empty() {
                    return Err(unsupported("function decorators", *span));
                }
                check_params(params)?;
                let index = self.child(span.offset, ChildBody::Stmts(body))?;
                self.make_callable(index, params, *span)?;
                self.access(name, true);
            }
            Stmt::Pass { .. } | Stmt::ScopeDecl { .. } => {}
            Stmt::TypeAlias { .. } => {}
            Stmt::Raise { value, cause, span } => {
                let Some(value) = value else {
                    if self.handler_depth == 0 {
                        return Err(unsupported("bare raise", *span));
                    }
                    self.emit(Opcode::Reraise);
                    return Ok(());
                };
                self.expr(value)?;
                if let Some(cause) = cause {
                    self.expr(cause)?;
                }
                self.span = *span;
                self.emit(if cause.is_some() {
                    Opcode::RaiseCause
                } else {
                    Opcode::Raise
                });
            }
            Stmt::Assert {
                cond,
                message,
                span,
            } => {
                let success = self.label();
                self.expr(cond)?;
                self.jump(Jump::True, success);
                self.emit(Opcode::PopTop);
                if let Some(message) = message {
                    self.expr(message)?;
                } else {
                    self.constant(Constant::None_);
                }
                self.span = *span;
                self.emit(Opcode::AssertFail);
                self.mark(success);
                self.emit(Opcode::PopTop);
            }
            Stmt::With { items, body, .. } => self.with_items(items, body)?,
            Stmt::Try {
                body,
                handlers,
                else_body,
                finally_body,
                span,
            } => {
                if let Some(finally_body) = finally_body {
                    let cleanup = self.label();
                    self.jump(Jump::Finally, cleanup);
                    self.finally_depth += 1;
                    if handlers.is_empty() {
                        self.stmts(body)?;
                        if let Some(else_body) = else_body {
                            self.stmts(else_body)?;
                        }
                    } else {
                        self.stmt(&Stmt::Try {
                            body: body.clone(),
                            handlers: handlers.clone(),
                            else_body: else_body.clone(),
                            finally_body: None,
                            span: *span,
                        })?;
                    }
                    self.finally_depth -= 1;
                    self.emit(Opcode::PopFinally);
                    self.mark(cleanup);
                    self.stmts(finally_body)?;
                    self.emit(Opcode::EndFinally);
                    return Ok(());
                }
                if handlers.is_empty() {
                    return Err(unsupported("try without handlers", *span));
                }
                let handler_start = self.label();
                let end = self.label();
                self.jump(Jump::Except, handler_start);
                self.stmts(body)?;
                self.emit(Opcode::PopExcept);
                if let Some(else_body) = else_body {
                    self.stmts(else_body)?;
                }
                self.jump(Jump::Always, end);
                self.mark(handler_start);
                for handler in handlers {
                    let next = self.label();
                    if !handler.types.is_empty() {
                        let matched = self.label();
                        for (name, _) in &handler.types {
                            let index = self.name_index(name);
                            self.emit(Opcode::ExceptionMatches(index));
                            self.jump(Jump::True, matched);
                            self.emit(Opcode::PopTop);
                        }
                        self.jump(Jump::Always, next);
                        self.mark(matched);
                        self.emit(Opcode::PopTop);
                    }
                    if let Some((target, _)) = &handler.target {
                        self.emit(Opcode::LoadCurrentException);
                        self.access(target, true);
                    }
                    self.handler_depth += 1;
                    self.stmts(&handler.body)?;
                    self.handler_depth -= 1;
                    if let Some((target, _)) = &handler.target {
                        self.emit(Opcode::PushUnbound);
                        self.access(target, true);
                    }
                    self.emit(Opcode::ClearException);
                    self.jump(Jump::Always, end);
                    self.mark(next);
                }
                self.emit(Opcode::Reraise);
                self.mark(end);
            }
            Stmt::AttrAssign {
                obj,
                name,
                value,
                span,
            } => {
                self.expr(value)?;
                self.access(obj, false);
                let index = self.name_index(name);
                self.span = *span;
                self.emit(Opcode::StoreAttr(index));
            }
            Stmt::ClassDef {
                name,
                decorators,
                bases,
                keywords,
                body,
                span,
                ..
            } => {
                let base_kinds: Vec<_> = bases
                    .iter()
                    .map(|base| {
                        self.import_names
                            .get(&base.name)
                            .cloned()
                            .unwrap_or_else(|| base.name.clone())
                    })
                    .collect();
                if !base_kinds.is_empty()
                    && base_kinds
                        .iter()
                        .all(|base| base == "TypedDict" || self.typed_dict_names.contains(base))
                {
                    if !decorators.is_empty() {
                        return Err(unsupported("TypedDict decorators", *span));
                    }
                    for member in body {
                        if !matches!(
                            member,
                            Stmt::AnnotatedAssign { value: None, .. } | Stmt::Pass { .. }
                        ) {
                            return Err(unsupported("TypedDict class member", stmt_span(member)));
                        }
                    }
                    let name_index = self.name_index(name);
                    self.emit(Opcode::MakeTypedDictClass(name_index));
                    self.access(name, true);
                    self.typed_dict_names.insert(name.clone());
                    return Ok(());
                }
                if base_kinds.as_slice() == ["NamedTuple"] {
                    if !decorators.is_empty() || !keywords.is_empty() {
                        return Err(unsupported("NamedTuple class options", *span));
                    }
                    let fields: Vec<_> = body
                        .iter()
                        .filter_map(|stmt| match stmt {
                            Stmt::AnnotatedAssign { target, .. } => Some(target.clone()),
                            _ => None,
                        })
                        .collect();
                    for field in &fields {
                        self.constant(Constant::Str(field.clone()));
                    }
                    self.emit(Opcode::MakeTuple(width(fields.len(), *span)?));
                    let mut defaults = 0usize;
                    for member in body {
                        match member {
                            Stmt::AnnotatedAssign {
                                target,
                                value: Some(value),
                                ..
                            } => {
                                self.constant(Constant::Str(target.clone()));
                                self.expr(value)?;
                                defaults += 1;
                            }
                            Stmt::AnnotatedAssign { value: None, .. } | Stmt::Pass { .. } => {}
                            _ => {
                                return Err(unsupported(
                                    "NamedTuple class member",
                                    stmt_span(member),
                                ))
                            }
                        }
                    }
                    self.emit(Opcode::MakeDict(width(defaults, *span)?));
                    let name_index = self.name_index(name);
                    self.emit(Opcode::MakeNamedTupleClass(name_index));
                    self.access(name, true);
                    return Ok(());
                }
                if base_kinds.as_slice() == ["Enum"] {
                    if !decorators.is_empty() || !keywords.is_empty() {
                        return Err(unsupported("enum class options", *span));
                    }
                    let mut members = 0usize;
                    for member in body {
                        match member {
                            Stmt::Assign { target, value, .. }
                            | Stmt::AnnotatedAssign {
                                target,
                                value: Some(value),
                                ..
                            } => {
                                self.constant(Constant::Str(target.clone()));
                                self.expr(value)?;
                                members += 1;
                            }
                            Stmt::Pass { .. } => {}
                            _ => return Err(unsupported("enum class member", stmt_span(member))),
                        }
                    }
                    self.emit(Opcode::MakeDict(width(members, *span)?));
                    let name_index = self.name_index(name);
                    self.emit(Opcode::MakeEnumClass(name_index));
                    self.access(name, true);
                    return Ok(());
                }
                let dataclass = decorators.len() == 1
                    && self
                        .import_names
                        .get(&decorators[0].name)
                        .is_some_and(|name| name == "dataclass");
                let protocol = base_kinds.iter().any(|base| base == "Protocol");
                let runtime_protocol = protocol
                    && decorators.len() == 1
                    && self
                        .import_names
                        .get(&decorators[0].name)
                        .is_some_and(|name| name == "runtime_checkable");
                if (!decorators.is_empty() && !dataclass && !runtime_protocol)
                    || !keywords.is_empty()
                {
                    return Err(unsupported("special class declaration", *span));
                }
                let mut dataclass_fields = Vec::new();
                let dataclass_options = if dataclass {
                    let options = ast::dataclass_options(&decorators[0])
                        .map_err(|_| unsupported("dataclass options", *span))?;
                    let mut kw_only = options.kw_only;
                    for member in body {
                        if let Stmt::AnnotatedAssign {
                            target,
                            annotation,
                            value,
                            span: member_span,
                        } = member
                        {
                            if is_kw_only_marker(annotation, &self.import_names) {
                                kw_only = true;
                            } else if !is_classvar(annotation, &self.import_names) {
                                let field_options = value
                                    .as_ref()
                                    .map(|value| {
                                        ast::dataclass_field_options_with_aliases(
                                            value,
                                            &self.import_names,
                                        )
                                    })
                                    .transpose()
                                    .map_err(|_| {
                                        unsupported("dataclass field options", *member_span)
                                    })?
                                    .flatten();
                                dataclass_fields.push(DataclassField {
                                    name: target.clone(),
                                    init: field_options.as_ref().is_none_or(|field| field.init),
                                    init_var: is_initvar(annotation, &self.import_names),
                                    kw_only: field_options
                                        .as_ref()
                                        .and_then(|field| field.kw_only)
                                        .unwrap_or(kw_only),
                                    default: field_options
                                        .as_ref()
                                        .map_or(value.is_some(), |field| field.default.is_some()),
                                    factory: field_options
                                        .as_ref()
                                        .is_some_and(|field| field.default_factory.is_some()),
                                    inherit_default: value.is_none(),
                                });
                            }
                        }
                    }
                    Some(options)
                } else {
                    None
                };
                let base_count = width(
                    base_kinds.iter().filter(|base| *base != "Protocol").count(),
                    *span,
                )?;
                for (base, kind) in bases.iter().zip(&base_kinds) {
                    if kind == "Protocol" {
                        continue;
                    }
                    if !self.plan.scopes[0]
                        .declarations
                        .iter()
                        .any(|(declared, _)| declared == &base.name)
                    {
                        return Err(unsupported("runtime class base", *span));
                    }
                    self.access(&base.name, false);
                }
                self.emit(Opcode::BeginClassNamespace);
                let previous_locals = std::mem::take(&mut self.class_locals);
                for member in body {
                    let member_name = match member {
                        Stmt::AnnotatedAssign {
                            target,
                            value: Some(value),
                            span: member_span,
                            ..
                        } if dataclass => {
                            match ast::dataclass_field_options_with_aliases(
                                value,
                                &self.import_names,
                            )
                            .map_err(|_| unsupported("dataclass field options", *member_span))?
                            {
                                Some(options) => {
                                    if let Some(factory) = options.default_factory {
                                        self.expr(&factory)?;
                                        let index =
                                            self.name_index(&DataclassField::factory_name(target));
                                        self.emit(Opcode::StoreClassName(index));
                                        continue;
                                    }
                                    let Some(default) = options.default else {
                                        continue;
                                    };
                                    self.expr(&default)?;
                                }
                                None => self.expr(value)?,
                            }
                            target
                        }
                        Stmt::AnnotatedAssign {
                            target,
                            value: Some(value),
                            ..
                        }
                        | Stmt::Assign { target, value, .. } => {
                            self.expr(value)?;
                            target
                        }
                        Stmt::FunctionDef {
                            name,
                            decorators,
                            params,
                            body,
                            span,
                            ..
                        } => {
                            if !decorators.is_empty() {
                                return Err(unsupported("method decorators", *span));
                            }
                            check_params(params)?;
                            let child = self.child(span.offset, ChildBody::Stmts(body))?;
                            self.make_callable(child, params, *span)?;
                            name
                        }
                        Stmt::AnnotatedAssign { value: None, .. } | Stmt::Pass { .. } => continue,
                        _ => return Err(unsupported("class body statement", stmt_span(member))),
                    };
                    let name_index = self.name_index(member_name);
                    self.emit(Opcode::StoreClassName(name_index));
                    self.class_locals.insert(member_name.clone());
                }
                self.class_locals = previous_locals;
                self.span = *span;
                self.emit(Opcode::EndClassNamespace);
                if dataclass {
                    for field in &dataclass_fields {
                        self.constant(Constant::Str(field.name.clone()));
                        self.constant(Constant::Int(field.flags()));
                    }
                    self.emit(Opcode::MakeDict(width(dataclass_fields.len(), *span)?));
                }
                if protocol {
                    let mut fields = 0;
                    for member in body {
                        let (member, method) = match member {
                            Stmt::AnnotatedAssign { target, .. } => (target, false),
                            Stmt::FunctionDef { name, .. } => (name, true),
                            _ => continue,
                        };
                        self.constant(Constant::Str(member.clone()));
                        self.constant(Constant::Bool(method));
                        fields += 1;
                    }
                    self.emit(Opcode::MakeDict(width(fields, *span)?));
                }
                let name_index = self.name_index(name);
                self.emit(if dataclass {
                    Opcode::MakeDataclassClass(name_index, base_count, {
                        let options = dataclass_options.unwrap();
                        DataclassFlags {
                            init: options.init,
                            repr: options.repr,
                            eq: options.eq,
                            frozen: options.frozen,
                            order: options.order,
                            unsafe_hash: options.unsafe_hash,
                            match_args: options.match_args,
                            slots: options.slots,
                        }
                    })
                } else if protocol {
                    Opcode::MakeProtocolClass(name_index, base_count, runtime_protocol)
                } else {
                    Opcode::MakeClass(name_index, base_count)
                });
                self.access(name, true);
            }
            Stmt::FromImport { import, names, .. }
                if import.level == 0
                    && matches!(
                        import.module.as_deref(),
                        Some("typing" | "dataclasses" | "enum")
                    ) =>
            {
                for (name, alias) in names {
                    self.import_names
                        .insert(alias.as_ref().unwrap_or(name).clone(), name.clone());
                }
            }
            Stmt::Import { names, span } => {
                for (name, alias) in names {
                    if name == "typing" {
                        for name in ["Protocol", "TypedDict", "NamedTuple", "ClassVar"] {
                            let module = alias.as_deref().unwrap_or("typing");
                            self.import_names
                                .insert(format!("{module}.{name}"), name.into());
                        }
                        continue;
                    }
                    let input = self.input.ok_or_else(|| unsupported("imports", *span))?;
                    let import = ast::ImportRef {
                        level: 0,
                        module: Some(name.clone()),
                    };
                    let module = input
                        .resolve_project_import(&import)
                        .ok_or_else(|| unsupported("imports", *span))?;
                    let root = module.split('.').next().expect("nonempty module name");
                    let name_index = self.name_index(&module);
                    self.emit(Opcode::ImportModule(name_index));
                    if alias.is_none() && root != module {
                        self.emit(Opcode::PopTop);
                        let root_index = self.name_index(root);
                        self.emit(Opcode::ImportModule(root_index));
                    }
                    self.access(alias.as_deref().unwrap_or(root), true);
                }
            }
            Stmt::FromImport {
                import,
                names,
                span,
            } => {
                let input = self.input.ok_or_else(|| unsupported("imports", *span))?;
                let module = input
                    .resolve_project_import(import)
                    .ok_or_else(|| unsupported("imports", *span))?;
                let module_index = self.name_index(&module);
                self.emit(Opcode::ImportModule(module_index));
                for (name, alias) in names {
                    if input.is_type_only_export(&module, name) {
                        continue;
                    }
                    self.emit(Opcode::DupTop);
                    let name_index = self.name_index(name);
                    self.emit(Opcode::ImportName(name_index));
                    self.access(alias.as_ref().unwrap_or(name), true);
                }
                self.emit(Opcode::PopTop);
            }
        }
        Ok(())
    }

    fn with_items(
        &mut self,
        items: &[ast::WithItem],
        body: &[Stmt],
    ) -> Result<(), CheckedCompileError> {
        let Some((item, rest)) = items.split_first() else {
            return self.stmts(body);
        };
        self.expr(&item.context)?;
        self.emit(Opcode::DupTop);
        let enter_name = self.name_index("__enter__");
        self.emit(Opcode::LoadAttr(enter_name));
        let enter_call = self.calls.len() as u32;
        self.calls.push(CallSite { args: vec![] });
        self.emit(Opcode::CallChecked(enter_call));
        let cleanup = self.label();
        self.jump(Jump::With, cleanup);
        if let Some(target) = &item.target {
            self.pattern(target)?;
        } else {
            self.emit(Opcode::PopTop);
        }
        self.with_items(rest, body)?;
        self.emit(Opcode::PopFinally);
        self.mark(cleanup);
        self.emit(Opcode::LoadWithExit);
        self.emit(Opcode::LoadPendingErrorType);
        self.emit(Opcode::LoadPendingErrorValue);
        self.constant(Constant::None_);
        let exit_call = self.calls.len() as u32;
        self.calls.push(CallSite {
            args: vec![CallArgKind::Positional; 3],
        });
        self.emit(Opcode::CallChecked(exit_call));
        self.emit(Opcode::FinishWith);
        self.emit(Opcode::EndFinally);
        Ok(())
    }

    fn loop_target(&mut self, target: &LoopTarget) -> Result<(), CheckedCompileError> {
        match target {
            LoopTarget::Name(name, _) => self.access(name, true),
            LoopTarget::Unpack(names) => {
                let span = names.first().map_or(self.span, |(_, span)| *span);
                self.emit(Opcode::UnpackSequence(width(names.len(), span)?));
                for (name, _) in names {
                    self.access(name, true);
                }
            }
            LoopTarget::Pattern(pattern) => self.pattern(pattern)?,
        }
        Ok(())
    }

    fn comprehension(
        &mut self,
        clauses: &[ast::CompClause],
        result: ComprehensionResult<'_>,
        span: Span,
    ) -> Result<(), CheckedCompileError> {
        let first = clauses
            .first()
            .expect("checker admits only nonempty comprehensions");
        let child_id = *self.plan.scopes[self.scope_id]
            .children
            .get(&span.offset)
            .expect("comprehension missing from binding plan");
        let mut child = Self::new(self.plan, self.types, child_id);
        child.emitting = self.emitting;
        child.import_names = self.import_names.clone();
        child.typed_dict_names = self.typed_dict_names.clone();
        child.span = span;
        child.emit(match result {
            ComprehensionResult::List(_) => Opcode::MakeList(0),
            ComprehensionResult::Dict(_, _) => Opcode::MakeDict(0),
            ComprehensionResult::Set(_) => Opcode::MakeSet(0),
        });
        child.access(COMP_RESULT, true);
        child.comprehension_clause(clauses, 0, &result)?;
        child.access(COMP_RESULT, false);
        child.emit(Opcode::ReturnValue);
        let index = self.nested.len() as u32;
        self.nested.push(Rc::new(child.finish()?));
        self.span = span;
        self.emit(Opcode::MakeCheckedClosure(index, 0));
        self.expr(&first.iterable)?;
        self.span = first.span;
        self.emit(Opcode::GetIter);
        let call = self.calls.len() as u32;
        self.calls.push(CallSite {
            args: vec![CallArgKind::Positional],
        });
        self.span = span;
        self.emit(Opcode::CallChecked(call));
        Ok(())
    }

    fn comprehension_clause(
        &mut self,
        clauses: &[ast::CompClause],
        index: usize,
        result: &ComprehensionResult<'_>,
    ) -> Result<(), CheckedCompileError> {
        use applepie_checker::Type;
        let clause = &clauses[index];
        let ty = self
            .types
            .type_at(clause.iterable.span().offset)
            .map(|(_, ty)| ty);
        if !matches!(
            ty,
            Some(
                Type::List(_)
                    | Type::Tuple(_)
                    | Type::VarTuple(_)
                    | Type::Dict(_, _)
                    | Type::Set(_)
                    | Type::Str
                    | Type::Class { .. }
            )
        ) {
            return Err(unsupported(
                "iteration over this type",
                clause.iterable.span(),
            ));
        }
        if index == 0 {
            self.access(COMP_ITER, false);
        } else {
            self.expr(&clause.iterable)?;
            self.span = clause.span;
            self.emit(Opcode::GetIter);
        }
        let start = self.label();
        let exhausted = self.label();
        self.mark(start);
        self.jump(Jump::ForNext, exhausted);
        self.loop_target(&clause.target)?;
        let mut filter_failures = Vec::new();
        for filter in &clause.filters {
            self.expr(filter)?;
            let failed = self.label();
            self.jump(Jump::False, failed);
            self.emit(Opcode::PopTop);
            filter_failures.push(failed);
        }
        if index + 1 < clauses.len() {
            self.comprehension_clause(clauses, index + 1, result)?;
        } else {
            self.access(COMP_RESULT, false);
            match result {
                ComprehensionResult::List(element) => {
                    self.expr(element)?;
                    self.emit(Opcode::ListAppend);
                    self.emit(Opcode::PopTop);
                }
                ComprehensionResult::Dict(key, value) => {
                    self.expr(key)?;
                    self.expr(value)?;
                    self.emit(Opcode::StoreSubscript);
                }
                ComprehensionResult::Set(element) => {
                    self.expr(element)?;
                    self.emit(Opcode::SetAdd);
                    self.emit(Opcode::PopTop);
                }
            }
        }
        self.jump(Jump::Always, start);
        for failed in filter_failures {
            self.mark(failed);
            self.emit(Opcode::PopTop);
            self.jump(Jump::Always, start);
        }
        self.mark(exhausted);
        Ok(())
    }

    fn pattern(&mut self, pattern: &ast::TargetPattern) -> Result<(), CheckedCompileError> {
        match pattern {
            ast::TargetPattern::Name(name, _) | ast::TargetPattern::Starred(name, _) => {
                self.access(name, true)
            }
            ast::TargetPattern::Sequence(items, span) => {
                width(items.len(), *span)?;
                if let Some(star) = items
                    .iter()
                    .position(|item| matches!(item, ast::TargetPattern::Starred(..)))
                {
                    self.emit(Opcode::UnpackEx(
                        width(star, *span)?,
                        width(items.len() - star - 1, *span)?,
                    ));
                } else {
                    self.emit(Opcode::UnpackSequence(width(items.len(), *span)?));
                }
                for item in items {
                    self.pattern(item)?;
                }
            }
        }
        Ok(())
    }
}

enum ChildBody<'a> {
    Stmts(&'a [Stmt]),
    Expr(&'a Expr),
}

fn check_params(params: &[ast::Param]) -> Result<(), CheckedCompileError> {
    let _ = params;
    Ok(())
}

fn stmt_span(stmt: &Stmt) -> Span {
    match stmt {
        Stmt::TypeAlias { span, .. }
        | Stmt::AnnotatedAssign { span, .. }
        | Stmt::Assign { span, .. }
        | Stmt::ChainAssign { span, .. }
        | Stmt::AugAssign { span, .. }
        | Stmt::AugTargetAssign { span, .. }
        | Stmt::UnpackAssign { span, .. }
        | Stmt::PatternAssign { span, .. }
        | Stmt::Pass { span }
        | Stmt::ScopeDecl { span, .. }
        | Stmt::Break { span }
        | Stmt::Continue { span }
        | Stmt::Raise { span, .. }
        | Stmt::Assert { span, .. }
        | Stmt::With { span, .. }
        | Stmt::Try { span, .. }
        | Stmt::AttrAssign { span, .. }
        | Stmt::SubscriptAssign { span, .. }
        | Stmt::ExprStmt { span, .. }
        | Stmt::Return { span, .. }
        | Stmt::If { span, .. }
        | Stmt::While { span, .. }
        | Stmt::For { span, .. }
        | Stmt::FunctionDef { span, .. }
        | Stmt::ClassDef { span, .. }
        | Stmt::Import { span, .. }
        | Stmt::FromImport { span, .. } => *span,
    }
}

impl Emitter<'_> {
    fn require_finite_iterable(&self, expr: &Expr) -> Result<(), CheckedCompileError> {
        if !matches!(
            self.types.type_at(expr.span().offset).map(|(_, ty)| ty),
            Some(
                applepie_checker::Type::List(_)
                    | applepie_checker::Type::Tuple(_)
                    | applepie_checker::Type::VarTuple(_)
                    | applepie_checker::Type::Dict(_, _)
                    | applepie_checker::Type::Set(_)
                    | applepie_checker::Type::Str
                    | applepie_checker::Type::Class { .. }
            )
        ) {
            return Err(unsupported("finite iterable required", expr.span()));
        }
        Ok(())
    }

    fn slice_bounds(
        &mut self,
        start: &Option<Box<Expr>>,
        stop: &Option<Box<Expr>>,
        step: &Option<Box<Expr>>,
    ) -> Result<(), CheckedCompileError> {
        for bound in [start, stop, step] {
            if let Some(value) = bound {
                self.expr(value)?;
            } else {
                self.constant(Constant::None_);
            }
        }
        Ok(())
    }

    fn make_callable(
        &mut self,
        index: u32,
        params: &[ast::Param],
        span: Span,
    ) -> Result<(), CheckedCompileError> {
        let defaults = width(
            params
                .iter()
                .filter(|param| param.default.is_some())
                .count(),
            span,
        )?;
        for param in params {
            if let Some(default) = &param.default {
                self.expr(default)?;
            }
        }
        self.span = span;
        self.emit(Opcode::MakeCheckedClosure(index, defaults));
        Ok(())
    }

    fn expr(&mut self, expr: &Expr) -> Result<(), CheckedCompileError> {
        if self.depth >= MAX_EXPR_DEPTH {
            return Err(CheckedCompileError::Compile(
                CompileError::ExpressionTooDeep { span: expr.span() },
            ));
        }
        self.depth += 1;
        let result = self.expr_inner(expr);
        self.depth -= 1;
        result
    }

    fn expr_inner(&mut self, expr: &Expr) -> Result<(), CheckedCompileError> {
        let span = expr.span();
        self.span = span;
        match expr {
            Expr::Int { value, .. } => self.constant(Constant::Int(*value)),
            Expr::Float { value, .. } => self.constant(Constant::Float(*value)),
            Expr::Str { value, .. } => self.constant(Constant::Str(value.clone())),
            Expr::Bool { value, .. } => self.constant(Constant::Bool(*value)),
            Expr::None_ { .. } => self.constant(Constant::None_),
            Expr::Name { name, .. } => {
                if self.class_locals.contains(name) {
                    let index = self.name_index(name);
                    self.emit(Opcode::LoadClassName(index));
                    return Ok(());
                }
                let scope = &self.plan.scopes[self.scope_id];
                if scope.globals.contains(name)
                    && !self.plan.scopes[0]
                        .declarations
                        .iter()
                        .any(|(declared, _)| declared == name)
                    && !matches!(
                        name.as_str(),
                        "print"
                            | "repr"
                            | "hasattr"
                            | "len"
                            | "push"
                            | "pop"
                            | "get"
                            | "has"
                            | "keys"
                            | "isinstance"
                            | "int"
                            | "bool"
                            | "float"
                            | "str"
                            | "set"
                            | "Exception"
                            | "ValueError"
                            | "TypeError"
                            | "RuntimeError"
                            | "KeyError"
                            | "IndexError"
                            | "AssertionError"
                            | "ZeroDivisionError"
                    )
                {
                    return Err(unsupported("runtime value for this name", span));
                }
                self.access(name, false);
            }
            Expr::Unary { op, expr, .. } => {
                self.expr(expr)?;
                self.span = span;
                self.emit(match op {
                    ast::UnaryOp::Neg => Opcode::UnaryNeg,
                    ast::UnaryOp::Not => Opcode::UnaryNot,
                });
            }
            Expr::Binary {
                op, left, right, ..
            } => {
                let opcode = binary_opcode(*op);
                self.expr(left)?;
                self.expr(right)?;
                self.span = span;
                self.emit(opcode);
            }
            Expr::Compare {
                op, left, right, ..
            } => {
                let opcode = Opcode::Compare(compare_op(*op, span)?);
                self.expr(left)?;
                self.expr(right)?;
                self.span = span;
                self.emit(opcode);
            }
            Expr::CompareChain { first, rest, .. } => {
                self.expr(first)?;
                let failed = self.label();
                let end = self.label();
                for (index, (op, right)) in rest.iter().enumerate() {
                    self.expr(right)?;
                    self.span = right.span();
                    if index + 1 == rest.len() {
                        self.emit(Opcode::Compare(compare_op(*op, span)?));
                    } else {
                        self.emit(Opcode::CompareKeepRight(compare_op(*op, span)?));
                        self.jump(Jump::False, failed);
                        self.emit(Opcode::PopTop);
                    }
                }
                self.jump(Jump::Always, end);
                self.mark(failed);
                self.emit(Opcode::SwapTop);
                self.emit(Opcode::PopTop);
                self.mark(end);
            }
            Expr::BoolOp {
                op, left, right, ..
            } => {
                let end = self.label();
                self.expr(left)?;
                self.span = span;
                self.jump(
                    if matches!(op, ast::BoolOpKind::And) {
                        Jump::False
                    } else {
                        Jump::True
                    },
                    end,
                );
                self.emit(Opcode::PopTop);
                self.expr(right)?;
                self.mark(end);
            }
            Expr::IfExp {
                cond, then, else_, ..
            } => {
                let else_label = self.label();
                let end = self.label();
                self.expr(cond)?;
                self.span = span;
                self.jump(Jump::False, else_label);
                self.emit(Opcode::PopTop);
                self.expr(then)?;
                self.jump(Jump::Always, end);
                self.mark(else_label);
                self.emit(Opcode::PopTop);
                self.expr(else_)?;
                self.mark(end);
            }
            Expr::Call { callee, args, .. } => {
                width(args.len(), span)?;
                if let Expr::Attribute { obj, name, .. } = callee.as_ref() {
                    use applepie_checker::typecheck::CollectionReceiver;
                    let receiver = self.types.collection_receiver(span);
                    if receiver == Some(CollectionReceiver::Dict) {
                        let method = match name.as_str() {
                            "get" => Some(DictMethod::Get),
                            "pop" => Some(DictMethod::Pop),
                            "setdefault" => Some(DictMethod::SetDefault),
                            "keys" => Some(DictMethod::Keys),
                            "values" => Some(DictMethod::Values),
                            "copy" => Some(DictMethod::Copy),
                            "clear" => Some(DictMethod::Clear),
                            _ => None,
                        };
                        if let Some(method) = method {
                            self.expr(obj)?;
                            for arg in args {
                                let CallArg::Positional { value, .. } = arg else {
                                    return Err(unsupported(
                                        "dictionary method argument form",
                                        span,
                                    ));
                                };
                                self.expr(value)?;
                            }
                            self.span = span;
                            self.emit(Opcode::CallDictMethod(method, width(args.len(), span)?));
                            return Ok(());
                        }
                    }
                    if receiver == Some(CollectionReceiver::Set) {
                        if let Some(method) = set_method(name) {
                            let argument = match args.as_slice() {
                                [] => None,
                                [CallArg::Positional { value, .. }] => Some(value),
                                _ => return Err(unsupported("set method argument form", span)),
                            };
                            if let Some(value) = argument {
                                if method.takes_iterable() {
                                    self.require_finite_iterable(value)?;
                                }
                            }
                            self.expr(obj)?;
                            if let Some(value) = argument {
                                self.expr(value)?;
                            }
                            self.span = span;
                            self.emit(Opcode::CallSetMethod(method));
                            return Ok(());
                        }
                    }
                    if receiver == Some(CollectionReceiver::List) {
                        let [CallArg::Positional { value, .. }] = args.as_slice() else {
                            return Err(unsupported("list method argument form", span));
                        };
                        self.expr(obj)?;
                        self.expr(value)?;
                        self.span = span;
                        self.emit(if name == "append" {
                            Opcode::ListAppend
                        } else {
                            Opcode::ListExtend
                        });
                        return Ok(());
                    }
                }
                self.expr(callee)?;
                let mut kinds = Vec::new();
                for arg in args {
                    let (kind, value) = match arg {
                        CallArg::Positional { value, .. } => (CallArgKind::Positional, value),
                        CallArg::Keyword { name, value, .. } => {
                            (CallArgKind::Keyword(name.clone()), value)
                        }
                        CallArg::Starred { value, .. } => {
                            if !matches!(
                                self.types.type_at(value.span().offset).map(|(_, ty)| ty),
                                Some(
                                    applepie_checker::Type::Tuple(_)
                                        | applepie_checker::Type::VarTuple(_)
                                        | applepie_checker::Type::List(_)
                                )
                            ) {
                                return Err(unsupported(
                                    "finite sequence expansion required",
                                    arg.span(),
                                ));
                            }
                            (CallArgKind::Starred, value)
                        }
                        CallArg::KwStarred { .. } => (CallArgKind::KwStarred, arg.value()),
                    };
                    kinds.push(kind);
                    self.expr(value)?;
                }
                let index = self.calls.len() as u32;
                self.calls.push(CallSite { args: kinds });
                self.span = span;
                self.emit(Opcode::CallChecked(index));
            }
            Expr::List { elements, .. } => {
                let count = width(elements.len(), span)?;
                for element in elements {
                    self.expr(element)?;
                }
                self.span = span;
                self.emit(Opcode::MakeList(count));
            }
            Expr::Set { elements, .. } => {
                let count = width(elements.len(), span)?;
                for element in elements {
                    self.expr(element)?;
                }
                self.span = span;
                self.emit(Opcode::MakeSet(count));
            }
            Expr::Tuple { elements, .. } => {
                let count = width(elements.len(), span)?;
                for element in elements {
                    self.expr(element)?;
                }
                self.span = span;
                self.emit(Opcode::MakeTuple(count));
            }
            Expr::Dict { entries, .. } => {
                let count = width(entries.len(), span)?;
                for (key, value) in entries {
                    self.expr(key)?;
                    self.expr(value)?;
                }
                self.span = span;
                self.emit(Opcode::MakeDict(count));
            }
            Expr::Subscript { obj, index, .. } => {
                self.expr(obj)?;
                if let Expr::Slice {
                    start, stop, step, ..
                } = index.as_ref()
                {
                    self.slice_bounds(start, stop, step)?;
                    self.span = span;
                    self.emit(Opcode::LoadSlice);
                } else {
                    self.expr(index)?;
                    self.span = span;
                    self.emit(Opcode::LoadSubscript);
                }
            }
            Expr::Lambda { params, body, .. } => {
                check_params(params)?;
                let index = self.child(span.offset, ChildBody::Expr(body))?;
                self.make_callable(index, params, span)?;
            }
            Expr::NamedExpr { target, value, .. } => {
                self.expr(value)?;
                self.emit(Opcode::DupTop);
                self.access(target, true);
            }
            Expr::Attribute { obj, name, .. } => {
                self.expr(obj)?;
                let index = self.name_index(name);
                self.span = span;
                self.emit(Opcode::LoadAttr(index));
            }
            Expr::Slice { .. } => return Err(unsupported("slices", span)),
            Expr::ListComp {
                element, clauses, ..
            } => self.comprehension(clauses, ComprehensionResult::List(element), span)?,
            Expr::DictComp {
                key,
                value,
                clauses,
                ..
            } => self.comprehension(clauses, ComprehensionResult::Dict(key, value), span)?,
            Expr::SetComp {
                element, clauses, ..
            } => self.comprehension(clauses, ComprehensionResult::Set(element), span)?,
            Expr::Ellipsis { .. } => self.constant(Constant::Ellipsis),
        }
        Ok(())
    }
}

fn compare_op(op: ast::CmpOp, _span: Span) -> Result<RuntimeCmp, CheckedCompileError> {
    Ok(match op {
        ast::CmpOp::Eq => RuntimeCmp::Eq,
        ast::CmpOp::NotEq => RuntimeCmp::NotEq,
        ast::CmpOp::Lt => RuntimeCmp::Lt,
        ast::CmpOp::LtEq => RuntimeCmp::LtEq,
        ast::CmpOp::Gt => RuntimeCmp::Gt,
        ast::CmpOp::GtEq => RuntimeCmp::GtEq,
        ast::CmpOp::In => RuntimeCmp::In,
        ast::CmpOp::NotIn => RuntimeCmp::NotIn,
        ast::CmpOp::Is => RuntimeCmp::Is,
        ast::CmpOp::IsNot => RuntimeCmp::IsNot,
    })
}

/// Compile the exact syntax tree accepted by the checker. All nested bodies
/// compile before a Program is returned, so capability failures cannot run
/// a prefix of the source file.
pub fn compile(input: &ExecutionInput<'_>) -> Result<Program, CheckedCompileError> {
    compile_continuation(input, 0).map(|(program, _)| program)
}

/// Compile the checked session together, and return the entry point for a
/// new top-level command. Earlier code supplies scope and type information
/// but is not re-executed.
pub fn compile_continuation(
    input: &ExecutionInput<'_>,
    previous_statements: usize,
) -> Result<(Program, usize), CheckedCompileError> {
    let module = input.module();
    let Some((previous, new)) = module.stmts.split_at_checked(previous_statements) else {
        return Err(CheckedCompileError::Compile(
            CompileError::InvalidCheckedInput {
                span: Span::new(1, 1, 0),
            },
        ));
    };
    let types = input.types();
    let plan = input.bindings();
    preflight_iterables(&module.stmts, types)?;
    // Traverse every statement, default, and nested expression with emission
    // disabled before allocating an executable instruction stream.
    let mut preflight = Emitter::new(plan, types, 0);
    preflight.input = Some(input);
    preflight.emitting = false;
    preflight.stmts(&module.stmts)?;
    let mut emitter = Emitter::new(plan, types, 0);
    emitter.input = Some(input);
    emitter.stmts(previous)?;
    let entry = emitter.instructions.len();
    emitter.stmts(new)?;
    let module = emitter.finish()?;
    Ok((
        Program {
            functions: module.nested.clone(),
            module,
            hoist_functions: false,
        },
        entry,
    ))
}

fn preflight_iterables(
    stmts: &[Stmt],
    types: &applepie_checker::TypeMap,
) -> Result<(), CheckedCompileError> {
    use applepie_checker::Type;
    for stmt in stmts {
        match stmt {
            Stmt::For {
                iterable,
                body,
                else_body,
                ..
            } => {
                let ty = types.type_at(iterable.span().offset).map(|(_, ty)| ty);
                if !matches!(
                    ty,
                    Some(
                        Type::List(_)
                            | Type::Tuple(_)
                            | Type::VarTuple(_)
                            | Type::Dict(_, _)
                            | Type::Set(_)
                            | Type::Str
                            | Type::Class { .. }
                    )
                ) {
                    return Err(unsupported("iteration over this type", iterable.span()));
                }
                preflight_iterables(body, types)?;
                if let Some(body) = else_body {
                    preflight_iterables(body, types)?;
                }
            }
            Stmt::While {
                body, else_body, ..
            } => {
                preflight_iterables(body, types)?;
                if let Some(body) = else_body {
                    preflight_iterables(body, types)?;
                }
            }
            Stmt::If {
                then_body,
                elifs,
                else_body,
                ..
            } => {
                preflight_iterables(then_body, types)?;
                for (_, body) in elifs {
                    preflight_iterables(body, types)?;
                }
                if let Some(body) = else_body {
                    preflight_iterables(body, types)?;
                }
            }
            Stmt::FunctionDef { body, .. } => preflight_iterables(body, types)?,
            _ => {}
        }
    }
    Ok(())
}
