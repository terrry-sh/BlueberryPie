//! Two-pass AST → bytecode compiler for ApplePie (P4, extended in M2 and M3).
//!
//! Pass 1 is `applepie-analyser`: it resolves every name to a local slot,
//! upvalue, or global index and gates the pipeline (invalid programs are
//! rejected there). Pass 2 (this crate) emits a [`CodeObject`] per scope,
//! walking the *lowered* AST (post-`for`-lowering) with the analysis
//! resolutions.
//!
//! M2 (see M2.md): `JUMP_IF_FALSE`/`JUMP_IF_TRUE` no longer pop the tested
//! value — every condition consumer emits an explicit `POP_TOP` on each
//! path. That enables Python's operand-yielding short-circuit `and`/`or`
//! and the conditional expression `a if cond else b`.
//!
//! M3 (see M3.md): legacy `def` statements are hoisted at module level (they
//! emit no module bytecode; the VM registers them). Checked module definitions
//! bind when their statement runs. Nested `def`s and
//! `lambda`s are compiled as child [`CodeObject`]s and materialized at
//! runtime with `MAKE_CLOSURE` against the enclosing frame's upvalues. The
//! compiler walks the AST in the same order the analyser collected its
//! function tree, so each nested scope lines up with
//! [`ResolvedScope::children`].
//!
//! The emitter guards against pathological expression nesting with a depth
//! counter (see [`MAX_EXPR_DEPTH`]) so a deeply nested AST cannot overflow the
//! host stack, matching DESIGN_DOC.md ("the compiler guards against
//! pathological AST nesting depth").

#![forbid(unsafe_code)]

pub mod checked;

use std::collections::HashMap;
use std::rc::Rc;

use applepie_analyser::{Access, ResolvedScope, Symbols};
use applepie_ast::{AssignTarget, BinOp, BoolOpKind, Expr, Module, Stmt, UnaryOp};
use applepie_bytecode::{CodeObject, Constant, Instruction, Opcode, Program, Upvalue, UpvalueKind};
use applepie_token::Span;

/// Maximum expression nesting the emitter will recurse into before failing
/// with [`CompileError::ExpressionTooDeep`].
///
/// M3 lowered this from 1000: in debug builds an `emit_expr` frame is ~2 KB,
/// so a guard firing at 1000 left essentially no margin against the test
/// threads' default 2 MB stack (and none at all on a 1 MB stack). Firing at
/// 500 keeps the recursion comfortably inside the stack while still allowing
/// far deeper nesting than any real program uses.
pub const MAX_EXPR_DEPTH: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompileError {
    ExpressionTooDeep { span: Span },
    TooManyBindings { span: Span },
    InvalidCheckedInput { span: Span },
    BytecodeLimit { span: Span },
}

impl std::fmt::Display for CompileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CompileError::ExpressionTooDeep { .. } => write!(f, "expression nesting too deep"),
            CompileError::TooManyBindings { .. } => {
                write!(f, "too many local or captured bindings for bytecode")
            }
            CompileError::InvalidCheckedInput { .. } => {
                write!(f, "checked execution input is incomplete")
            }
            CompileError::BytecodeLimit { .. } => {
                write!(f, "bytecode operand or jump limit exceeded")
            }
        }
    }
}

/// Compile a lowered module into a [`Program`] using the resolutions from
/// [`applepie_analyser::analyse`]. The caller gates on analysis diagnostics —
/// this function assumes analysis succeeded and only reads slot/global
/// indices. `For` nodes should already have been rewritten by
/// `applepie_parser::lower_for_loops`; any that remain are emitted body-only
/// as a defensive fallback.
pub fn compile(module: &Module, symbols: &Symbols) -> Result<Program, CompileError> {
    if symbols
        .functions
        .iter()
        .any(|scope| scope.locals.len() > 256 || scope.upvalues.len() > 256)
    {
        return Err(CompileError::TooManyBindings {
            span: Span::new(1, 1, 0),
        });
    }
    let mut module_emitter = Emitter::new(symbols, &symbols.module, "module");
    module_emitter.emit_stmts(&module.stmts)?;
    let module_code = module_emitter.finish();
    Ok(Program {
        functions: module_code.nested.clone(),
        module: module_code,
        hoist_functions: true,
    })
}

/// The body of one scope: a `def` body is statements, a `lambda` body is a
/// single expression. The lifetime is the AST's, independent of the emitter's
/// borrow of the symbols table.
#[derive(Clone, Copy)]
enum FnBody<'b> {
    Stmts(&'b [Stmt]),
    Expr(&'b Expr),
}

#[derive(Clone, Copy)]
enum JumpKind {
    Uncond,
    IfFalse,
    IfTrue,
}

struct Emitter<'a> {
    symbols: &'a Symbols,
    scope: &'a ResolvedScope,
    name: String,
    constants: Vec<Constant>,
    instrs: Vec<Instruction>,
    /// Child code objects built so far; indexes become `MAKE_CLOSURE`
    /// operands (against this scope's own code, so `nested` travels with it).
    nested: Vec<Rc<CodeObject>>,
    labels: HashMap<usize, usize>,
    patches: HashMap<usize, Vec<usize>>,
    next_label: usize,
    /// Position into `scope.children` for the next nested `def`/`lambda`
    /// encountered while emitting.
    child_cursor: usize,
    cur_span: Span,
    depth: usize,
}

impl<'a> Emitter<'a> {
    fn new(symbols: &'a Symbols, scope: &'a ResolvedScope, name: &str) -> Self {
        Emitter {
            symbols,
            scope,
            name: name.to_string(),
            constants: Vec::new(),
            instrs: Vec::new(),
            nested: Vec::new(),
            labels: HashMap::new(),
            patches: HashMap::new(),
            next_label: 0,
            child_cursor: 0,
            cur_span: Span::new(0, 0, 0),
            depth: 0,
        }
    }

    fn add_const(&mut self, c: Constant) -> u32 {
        match self.constants.iter().position(|existing| existing == &c) {
            Some(i) => i as u32,
            None => {
                let i = self.constants.len() as u32;
                self.constants.push(c);
                i
            }
        }
    }

    fn ip(&self) -> usize {
        self.instrs.len()
    }

    fn emit(&mut self, opcode: Opcode, span: Span) {
        self.instrs.push(Instruction { opcode, span });
    }

    fn label(&mut self) -> usize {
        let l = self.next_label;
        self.next_label += 1;
        l
    }

    fn mark(&mut self, label: usize) {
        self.labels.insert(label, self.ip());
    }

    fn jump_to(&mut self, kind: JumpKind, label: usize, span: Span) {
        let idx = self.instrs.len();
        let placeholder = match kind {
            JumpKind::Uncond => Opcode::Jump(0),
            JumpKind::IfFalse => Opcode::JumpIfFalse(0),
            JumpKind::IfTrue => Opcode::JumpIfTrue(0),
        };
        self.instrs.push(Instruction {
            opcode: placeholder,
            span,
        });
        self.patches.entry(label).or_default().push(idx);
    }

    /// The next child scope in source order (aligned with the analyser's
    /// `ResolvedScope::children`).
    fn take_child(&mut self) -> usize {
        let idx = self.scope.children[self.child_cursor];
        self.child_cursor += 1;
        idx
    }

    /// Recursively compile a child scope (a nested `def` or `lambda`) and
    /// append it to this scope's `nested`, returning its index.
    fn emit_child(&mut self, child_idx: usize, body: FnBody<'_>) -> Result<usize, CompileError> {
        let child_scope = &self.symbols.functions[child_idx];
        let name = child_scope
            .name
            .clone()
            .unwrap_or_else(|| "?unknown".to_string());
        let mut child = Emitter::new(self.symbols, child_scope, &name);
        match body {
            FnBody::Stmts(stmts) => child.emit_stmts(stmts)?,
            FnBody::Expr(expr) => {
                child.emit_expr(expr)?;
                child.emit(Opcode::ReturnValue, child.cur_span);
            }
        }
        let pos = self.nested.len();
        self.nested.push(Rc::new(child.finish()));
        Ok(pos)
    }

    fn finish(self) -> CodeObject {
        let upvalues = self.upvalue_descriptors();
        let Emitter {
            symbols: _,
            scope,
            name,
            constants,
            instrs,
            nested,
            labels,
            patches,
            next_label: _,
            child_cursor: _,
            cur_span: _,
            depth: _,
        } = self;
        let mut instrs = instrs;
        for (label, refs) in &patches {
            let target = *labels.get(label).expect("jump target never marked") as i32;
            for &idx in refs {
                let opcode = &mut instrs[idx].opcode;
                match opcode {
                    Opcode::Jump(_) => *opcode = Opcode::Jump(target),
                    Opcode::JumpIfFalse(_) => *opcode = Opcode::JumpIfFalse(target),
                    Opcode::JumpIfTrue(_) => *opcode = Opcode::JumpIfTrue(target),
                    _ => unreachable!("only jump opcodes are patched"),
                }
            }
        }
        CodeObject {
            name,
            param_count: scope.param_count,
            signature: None,
            local_count: scope.local_count(),
            locals: scope.locals.clone(),
            globals: scope.globals.clone(),
            upvalues,
            constants,
            calls: Vec::new(),
            nested,
            instructions: instrs,
        }
    }

    /// How this scope's upvalues resolve against the frame that executes
    /// `MAKE_CLOSURE` (its parent): a parent local slot, or a forwarded
    /// parent upvalue (transitive capture). Module-level scopes have none.
    fn upvalue_descriptors(&self) -> Vec<Upvalue> {
        let Some(parent_idx) = self.scope.parent else {
            return Vec::new();
        };
        let parent = &self.symbols.functions[parent_idx];
        self.scope
            .upvalues
            .iter()
            .map(|name| {
                let kind = match parent.local_index(name) {
                    Some(slot) => UpvalueKind::Local(slot as u8),
                    None => {
                        // The analyser forwards every capture through silent
                        // intermediates, so the parent holds the name as an
                        // upvalue whenever it is not a local.
                        let k = parent.upvalue_index(name).unwrap_or_else(|| {
                            panic!("upvalue `{name}` has no binding in its parent")
                        });
                        UpvalueKind::Upvalue(k as u8)
                    }
                };
                Upvalue {
                    name: name.clone(),
                    kind,
                }
            })
            .collect()
    }

    fn emit_stmts(&mut self, stmts: &[Stmt]) -> Result<(), CompileError> {
        for stmt in stmts {
            self.emit_stmt(stmt)?;
        }
        Ok(())
    }

    fn emit_stmt(&mut self, stmt: &Stmt) -> Result<(), CompileError> {
        self.cur_span = stmt_span(stmt);
        match stmt {
            Stmt::Assign { target, value, .. } => match target {
                AssignTarget::Name(name) => {
                    self.emit_expr(value)?;
                    self.emit_store(name);
                }
                AssignTarget::Subscript { obj, index, .. } => {
                    self.emit_expr(obj)?;
                    self.emit_expr(index)?;
                    self.emit_expr(value)?;
                    self.emit(Opcode::StoreSubscript, self.cur_span);
                }
                // `a, b = value`: evaluate the RHS, unpack it, then store each
                // target in order (nested tuple targets recurse).
                AssignTarget::Tuple { items, .. } => {
                    self.emit_expr(value)?;
                    self.emit_unpack(items)?;
                }
            },
            Stmt::ExprStmt { expr, .. } => {
                self.emit_expr(expr)?;
                self.emit(Opcode::PopTop, self.cur_span);
            }
            Stmt::Nonlocal { .. } | Stmt::Global { .. } => {
                // Declarations resolve names during analysis; they emit no
                // bytecode (reads/writes use GET/STORE_UPVALUE or
                // LOAD/STORE_GLOBAL via the resolved Access).
            }
            Stmt::Return { value, .. } => {
                match value {
                    Some(v) => self.emit_expr(v)?,
                    None => {
                        let c = self.add_const(Constant::None_);
                        self.emit(Opcode::LoadConst(c), self.cur_span);
                    }
                }
                self.emit(Opcode::ReturnValue, self.cur_span);
            }
            Stmt::If {
                cond,
                then_body,
                elifs,
                else_body,
                ..
            } => {
                let end = self.label();
                let mut fail: Option<usize> = None;
                let arms: Vec<(&Expr, &[Stmt])> = std::iter::once((cond, then_body.as_slice()))
                    .chain(elifs.iter().map(|(c, b)| (c, b.as_slice())))
                    .collect();
                for (c, body) in arms.iter() {
                    if let Some(prev) = fail {
                        // The previous arm's condition jumped here, still on
                        // the stack (conditional jumps no longer pop).
                        self.mark(prev);
                        self.emit(Opcode::PopTop, self.cur_span);
                    }
                    self.emit_expr(c)?;
                    let arm_fail = self.label();
                    self.jump_to(JumpKind::IfFalse, arm_fail, self.cur_span);
                    self.emit(Opcode::PopTop, self.cur_span);
                    self.emit_stmts(body)?;
                    // Every arm must skip the fail-cleanup that follows it
                    // (and any `else` body): the taken path already popped its
                    // own condition, so it can never fall through into the
                    // fail label's POP_TOP.
                    self.jump_to(JumpKind::Uncond, end, self.cur_span);
                    fail = Some(arm_fail);
                }
                if let Some(prev) = fail {
                    self.mark(prev);
                    self.emit(Opcode::PopTop, self.cur_span);
                }
                if let Some(else_body) = else_body {
                    self.emit_stmts(else_body)?;
                }
                self.mark(end);
            }
            Stmt::While { cond, body, .. } => {
                let start = self.label();
                self.mark(start);
                self.emit_expr(cond)?;
                let end = self.label();
                self.jump_to(JumpKind::IfFalse, end, self.cur_span);
                self.emit(Opcode::PopTop, self.cur_span);
                self.emit_stmts(body)?;
                self.jump_to(JumpKind::Uncond, start, self.cur_span);
                self.mark(end);
                self.emit(Opcode::PopTop, self.cur_span);
            }
            Stmt::For { body, .. } | Stmt::ForIn { body, .. } => {
                // Defensive: normal callers lower `For`/`ForIn` away before
                // compiling.
                self.emit_stmts(body)?;
            }
            Stmt::FunctionDef { name, body, .. } => {
                let child_idx = self.take_child();
                let pos = self.emit_child(child_idx, FnBody::Stmts(body.as_slice()))?;
                if self.scope.name.is_some() {
                    // Nested defs and checked module defs bind at execution
                    // time. Legacy module defs are hoisted instead.
                    self.emit(Opcode::MakeClosure(pos as u32), self.cur_span);
                    self.emit_store(name);
                }
            }
        }
        Ok(())
    }

    fn emit_store(&mut self, name: &str) {
        match self.scope.resolve(name) {
            Access::Local(i) => self.emit(Opcode::StoreFast(i as u8), self.cur_span),
            Access::Upvalue(i) => self.emit(Opcode::StoreUpvalue(i as u8), self.cur_span),
            Access::Global(i) => self.emit(Opcode::StoreGlobal(i as u32), self.cur_span),
        }
    }

    /// Emit an `UNPACK_SEQUENCE` followed by a store per item, recursing for
    /// nested tuple targets. The RHS value is on the stack; `UnpackSequence(n)`
    /// replaces it with `n` items (first item on top), so in-order stores pop
    /// each target's value in source order.
    fn emit_unpack(&mut self, items: &[AssignTarget]) -> Result<(), CompileError> {
        self.emit(Opcode::UnpackSequence(items.len() as u8), self.cur_span);
        for item in items {
            match item {
                AssignTarget::Name(name) => self.emit_store(name),
                AssignTarget::Subscript { obj, index, .. } => {
                    // Rejected at parse time inside tuple targets; handled
                    // defensively (loads obj/index under the value on top is
                    // only valid when the value is the last pushed item).
                    self.emit_expr(obj)?;
                    self.emit_expr(index)?;
                    self.emit(Opcode::StoreSubscript, self.cur_span);
                }
                AssignTarget::Tuple { items: inner, .. } => {
                    self.emit_unpack(inner)?;
                }
            }
        }
        Ok(())
    }

    fn emit_load(&mut self, name: &str) {
        match self.scope.resolve(name) {
            Access::Local(i) => self.emit(Opcode::LoadFast(i as u8), self.cur_span),
            Access::Upvalue(i) => self.emit(Opcode::GetUpvalue(i as u8), self.cur_span),
            Access::Global(i) => self.emit(Opcode::LoadGlobal(i as u32), self.cur_span),
        }
    }

    fn emit_expr(&mut self, expr: &Expr) -> Result<(), CompileError> {
        self.depth += 1;
        if self.depth > MAX_EXPR_DEPTH {
            self.depth -= 1;
            return Err(CompileError::ExpressionTooDeep {
                span: self.cur_span,
            });
        }
        // A single frame per nesting level keeps the guard's budget well
        // inside the host stack in debug builds: `emit_expr` recurses into
        // itself rather than through a second function frame.
        match expr {
            Expr::Int(n) => self.emit_literal(Constant::Int(*n)),
            Expr::Float(x) => self.emit_literal(Constant::Float(*x)),
            Expr::Str(s) => self.emit_literal(Constant::Str(s.clone())),
            Expr::Bool(b) => self.emit_literal(Constant::Bool(*b)),
            Expr::None_ => self.emit_literal(Constant::None_),
            Expr::Name { name, .. } => self.emit_load(name),
            Expr::Unary {
                op: UnaryOp::Neg,
                expr,
                ..
            } => {
                self.emit_expr(expr)?;
                self.emit(Opcode::UnaryNeg, self.cur_span);
            }
            Expr::Unary {
                op: UnaryOp::Not,
                expr,
                ..
            } => {
                self.emit_expr(expr)?;
                self.emit(Opcode::UnaryNot, self.cur_span);
            }
            Expr::Binary {
                op, left, right, ..
            } => {
                self.emit_expr(left)?;
                self.emit_expr(right)?;
                let opcode = match op {
                    BinOp::Add => Opcode::BinaryAdd,
                    BinOp::Sub => Opcode::BinarySub,
                    BinOp::Mul => Opcode::BinaryMul,
                    BinOp::Div => Opcode::BinaryDiv,
                    BinOp::Mod => Opcode::BinaryMod,
                };
                self.emit(opcode, self.cur_span);
            }
            Expr::Compare {
                op, left, right, ..
            } => {
                self.emit_expr(left)?;
                self.emit_expr(right)?;
                self.emit(Opcode::Compare(*op), self.cur_span);
            }
            Expr::BoolOp {
                op, left, right, ..
            } => {
                // Python short-circuit: `and` yields `left` when it is falsy,
                // `or` yields `left` when it is truthy; otherwise `right`.
                // The conditional jump peeks, so the deciding operand is the
                // value left on the stack.
                let done = self.label();
                match op {
                    BoolOpKind::And => {
                        self.emit_expr(left)?;
                        self.jump_to(JumpKind::IfFalse, done, self.cur_span);
                        self.emit(Opcode::PopTop, self.cur_span);
                        self.emit_expr(right)?;
                    }
                    BoolOpKind::Or => {
                        self.emit_expr(left)?;
                        self.jump_to(JumpKind::IfTrue, done, self.cur_span);
                        self.emit(Opcode::PopTop, self.cur_span);
                        self.emit_expr(right)?;
                    }
                }
                self.mark(done);
            }
            Expr::IfExp {
                cond, then, else_, ..
            } => {
                let else_label = self.label();
                let done = self.label();
                self.emit_expr(cond)?;
                self.jump_to(JumpKind::IfFalse, else_label, self.cur_span);
                self.emit(Opcode::PopTop, self.cur_span);
                self.emit_expr(then)?;
                self.jump_to(JumpKind::Uncond, done, self.cur_span);
                self.mark(else_label);
                self.emit(Opcode::PopTop, self.cur_span);
                self.emit_expr(else_)?;
                self.mark(done);
            }
            Expr::Call { name, args, .. } => {
                self.emit_load(name);
                for a in args {
                    self.emit_expr(a)?;
                }
                self.emit(Opcode::CallFunction(args.len() as u8), self.cur_span);
            }
            Expr::List { elements, .. } => {
                for el in elements {
                    self.emit_expr(el)?;
                }
                self.emit(Opcode::MakeList(elements.len() as u8), self.cur_span);
            }
            Expr::Tuple { elements, .. } => {
                for el in elements {
                    self.emit_expr(el)?;
                }
                self.emit(Opcode::MakeTuple(elements.len() as u8), self.cur_span);
            }
            Expr::Dict { entries, .. } => {
                for (k, v) in entries {
                    self.emit_expr(k)?;
                    self.emit_expr(v)?;
                }
                self.emit(Opcode::MakeDict(entries.len() as u8), self.cur_span);
            }
            Expr::Subscript { obj, index, .. } => {
                self.emit_expr(obj)?;
                self.emit_expr(index)?;
                self.emit(Opcode::LoadSubscript, self.cur_span);
            }
            Expr::Lambda { body, .. } => {
                let child_idx = self.take_child();
                let pos = self.emit_child(child_idx, FnBody::Expr(body.as_ref()))?;
                self.emit(Opcode::MakeClosure(pos as u32), self.cur_span);
            }
        }
        self.depth -= 1;
        Ok(())
    }

    fn emit_literal(&mut self, c: Constant) {
        let idx = self.add_const(c);
        self.emit(Opcode::LoadConst(idx), self.cur_span);
    }
}

fn stmt_span(stmt: &Stmt) -> Span {
    match stmt {
        Stmt::Assign { span, .. }
        | Stmt::ExprStmt { span, .. }
        | Stmt::Nonlocal { span, .. }
        | Stmt::Global { span, .. }
        | Stmt::Return { span, .. }
        | Stmt::If { span, .. }
        | Stmt::While { span, .. }
        | Stmt::For { span, .. }
        | Stmt::ForIn { span, .. }
        | Stmt::FunctionDef { span, .. } => *span,
    }
}
