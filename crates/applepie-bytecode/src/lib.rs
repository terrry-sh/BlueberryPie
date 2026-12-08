//! Bytecode instruction set, `CodeObject`, and disassembler for ApplePie (P4).
//!
//! The opcode vocabulary is the DESIGN_DOC.md table ("M1 Detailed Design →
//! Bytecode"), with the operand folded into each variant as a typed payload
//! rather than a separate `(opcode, arg)` pair. Implementation additions over
//! the doc table: `POP_TOP` (statement-level expressions must discard their
//! value), `UNARY_NOT` (`not` is expression-level in M1's grammar), and
//! `JUMP_IF_TRUE` (needed for `or` short-circuiting in `for`-loop lowering).
//! M3 adds `MAKE_CLOSURE` (closures/first-class functions) and the upvalue
//! load/store pair (see M3.md).
//!
//! Every [`Instruction`] carries the [`Span`] of its source statement so the
//! VM can render `line:col` errors at runtime (P5).

#![forbid(unsafe_code)]

use std::fmt;
use std::rc::Rc;

use applepie_ast::CmpOp;
use applepie_token::Span;

/// A compile-time constant. Mirrors the M1 object model's value kinds; the VM
/// (P5) maps these onto its runtime `Object`.
#[derive(Debug, Clone, PartialEq)]
pub enum Constant {
    Int(i64),
    Float(f64),
    Str(String),
    Bool(bool),
    None_,
    Ellipsis,
}

/// A typed instruction: the opcode plus its operand, if any.
///
/// Operand meaning:
/// - `LoadConst(i)` / `LoadGlobal(i)` / `StoreGlobal(i)`: index into
///   `CodeObject::constants` / `::globals`.
/// - `LoadFast(i)` / `StoreFast(i)`: local slot, < 256.
/// - `Compare(op)`: a `CmpOp` discriminant.
/// - `Jump(t)` / `JumpIfFalse(t)` / `JumpIfTrue(t)`: absolute target as an
///   index into `CodeObject::instructions`. Since M2 the conditional jumps
///   test the top of stack *without* popping it; the compiler balances every
///   condition with an explicit `PopTop` on each path (see M2.md).
/// - `CallFunction(n)`: argument count, < 256.
/// - `MakeClosure(i)`: index into `CodeObject::nested`; the resulting closure
///   captures the current frame's upvalues described by the target code.
/// - `GetUpvalue(i)` / `StoreUpvalue(i)`: index into the frame's upvalue array.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opcode {
    LoadConst(u32),
    LoadFast(u8),
    StoreFast(u8),
    LoadGlobal(u32),
    StoreGlobal(u32),
    /// Load a module from the already compiled project, initializing it once.
    ImportModule(u32),
    /// Read a name from an imported module, reporting ImportError if absent.
    ImportName(u32),
    PopTop,
    DupTop,
    SwapTop,
    BinaryAdd,
    BinarySub,
    BinaryMul,
    BinaryDiv,
    BinaryMod,
    BinaryBitOr,
    BinaryBitAnd,
    BinaryBitXor,
    InPlaceAdd,
    InPlaceSetSub,
    InPlaceSetOr,
    InPlaceSetAnd,
    InPlaceSetXor,
    UnaryNeg,
    UnaryNot,
    Compare(CmpOp),
    /// Compare the two top values while retaining the right operand for a
    /// following link in a checked comparison chain.
    CompareKeepRight(CmpOp),
    Jump(i32),
    JumpIfFalse(i32),
    JumpIfTrue(i32),
    CallFunction(u8),
    /// Checked call-site descriptor in `CodeObject::calls`.
    CallChecked(u32),
    MakeClosure(u32),
    /// Create a checked callable, consuming evaluated defaults in parameter
    /// order. The second operand is the count of default values on the stack.
    MakeCheckedClosure(u32, u8),
    /// Pop a namespace dict and `n` bases, then construct a class named by
    /// the global-name table entry.
    MakeClass(u32, u8),
    MakeProtocolClass(u32, u8, bool),
    MakeTypedDictClass(u32),
    MakeNamedTupleClass(u32),
    MakeDataclassClass(u32, u8, DataclassFlags),
    MakeEnumClass(u32),
    BeginClassNamespace,
    LoadClassName(u32),
    StoreClassName(u32),
    EndClassNamespace,
    Raise,
    RaiseCause,
    AssertFail,
    SetupExcept(i32),
    PopExcept,
    ExceptionMatches(u32),
    LoadCurrentException,
    ClearException,
    Reraise,
    PushUnbound,
    SetupFinally(i32),
    PopFinally,
    EndFinally,
    TransferJump(i32),
    SetupWith(i32),
    LoadWithExit,
    LoadPendingErrorType,
    LoadPendingErrorValue,
    FinishWith,
    LoadAttr(u32),
    StoreAttr(u32),
    /// Field write performed only by a synthesized dataclass initializer.
    InitializeAttr(u32),
    /// Test an optional factory parameter without reading an unbound local.
    JumpIfLocalBound(u8, i32),
    GetUpvalue(u8),
    StoreUpvalue(u8),
    /// Pop `n` elements (top = last) and push a list containing them (M5).
    MakeList(u8),
    MakeSet(u8),
    /// Pop `2n` values as key/value pairs (top = last value) and push a dict
    /// (M5). Duplicate keys: last write wins.
    MakeDict(u8),
    /// Pop `n` elements (top = last) and push an immutable tuple containing
    /// them (M6).
    MakeTuple(u8),
    /// Pop a tuple/list, validate its length is `n`, and push its items
    /// right-to-left so the first item ends on top (CPython UNPACK_SEQUENCE;
    /// M6). Length mismatch raises `ValueError`.
    UnpackSequence(u8),
    UnpackEx(u8, u8),
    /// Pop an index, pop a container, push `container[index]` (M5).
    LoadSubscript,
    LoadSubscriptKeep,
    /// Pop a value, pop an index, pop a container; store `container[index] =
    /// value` (M5).
    StoreSubscript,
    /// Checked assignment evaluates the value before the target and index.
    /// Stack order is value, container, index (top).
    StoreSubscriptValueFirst,
    LoadSlice,
    StoreSlice,
    ListAppend,
    ListExtend,
    SetAdd,
    CallSetMethod(SetMethod),
    CallDictMethod(DictMethod, u8),
    /// Replace an iterable with a rooted runtime iterator.
    GetIter,
    /// Advance the iterator at stack top, pushing an item, or pop it and
    /// jump to `target` on exhaustion.
    ForIter(i32),
    ReturnValue,
}

/// Runtime behavior selected by the checked dataclass decorator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DataclassFlags {
    pub init: bool,
    pub repr: bool,
    pub eq: bool,
    pub frozen: bool,
    pub order: bool,
    pub unsafe_hash: bool,
    pub match_args: bool,
    pub slots: bool,
}

/// Field information that survives class creation and is inherited by a
/// later dataclass, regardless of which module defines the subclass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataclassField {
    pub name: String,
    pub init: bool,
    pub init_var: bool,
    pub kw_only: bool,
    pub default: bool,
    pub factory: bool,
    pub inherit_default: bool,
}

impl DataclassField {
    pub fn flags(&self) -> i64 {
        [
            self.init,
            self.init_var,
            self.kw_only,
            self.default,
            self.factory,
            self.inherit_default,
        ]
        .into_iter()
        .enumerate()
        .fold(0, |flags, (index, present)| {
            flags | (i64::from(present) << index)
        })
    }

    pub fn from_flags(name: String, flags: i64) -> Self {
        Self {
            name,
            init: flags & 1 != 0,
            init_var: flags & 2 != 0,
            kw_only: flags & 4 != 0,
            default: flags & 8 != 0,
            factory: flags & 16 != 0,
            inherit_default: flags & 32 != 0,
        }
    }

    pub fn factory_name(name: &str) -> String {
        format!("\0factory:{name}")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DictMethod {
    Get,
    Pop,
    SetDefault,
    Keys,
    Values,
    Copy,
    Clear,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetMethod {
    Add,
    Discard,
    Remove,
    Pop,
    Clear,
    Copy,
    Update,
    IntersectionUpdate,
    DifferenceUpdate,
    SymmetricDifferenceUpdate,
    Union,
    Intersection,
    Difference,
    SymmetricDifference,
    IsSubset,
    IsSuperset,
    IsDisjoint,
}

impl SetMethod {
    pub fn takes_iterable(self) -> bool {
        matches!(
            self,
            Self::Update
                | Self::IntersectionUpdate
                | Self::DifferenceUpdate
                | Self::SymmetricDifferenceUpdate
                | Self::Union
                | Self::Intersection
                | Self::Difference
                | Self::SymmetricDifference
                | Self::IsSubset
                | Self::IsSuperset
                | Self::IsDisjoint
        )
    }

    pub fn takes_argument(self) -> bool {
        self.takes_iterable() || matches!(self, Self::Add | Self::Discard | Self::Remove)
    }
}

/// How a closure obtains an upvalue from the enclosing frame:
/// - `Local(slot)`: read from the current frame's local slot (the binding lives
///   in the enclosing function whose code is executing).
/// - `Upvalue(k)`: forward the current frame's own upvalue `k` (transitive
///   capture through a silent intermediate).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpvalueKind {
    Local(u8),
    Upvalue(u8),
}

/// One captured name for a `CodeObject`: how to resolve it against the frame
/// that creates the closure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upvalue {
    pub name: String,
    pub kind: UpvalueKind,
}

/// One instruction with the source location of the statement that produced it.
#[derive(Debug, Clone, PartialEq)]
pub struct Instruction {
    pub opcode: Opcode,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamKind {
    PositionalOnly,
    PositionalOrKeyword,
    VarPositional,
    KeywordOnly,
    VarKeyword,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParamSignature {
    pub name: String,
    pub kind: ParamKind,
    pub has_default: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallSite {
    pub args: Vec<CallArgKind>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallArgKind {
    Positional,
    Keyword(String),
    Starred,
    KwStarred,
}

/// A compiled scope: a function body or the module top level.
#[derive(Debug, Clone, PartialEq)]
pub struct CodeObject {
    pub name: String,
    pub param_count: usize,
    /// Present on checked functions; legacy functions use `param_count`.
    pub signature: Option<Vec<ParamSignature>>,
    pub local_count: usize,
    pub locals: Vec<String>,
    pub globals: Vec<String>,
    pub upvalues: Vec<Upvalue>,
    pub constants: Vec<Constant>,
    pub calls: Vec<CallSite>,
    /// Child code objects (nested functions and lambdas) reachable via
    /// `MAKE_CLOSURE`; indexes into this vector while executing *this* scope.
    pub nested: Vec<Rc<CodeObject>>,
    pub instructions: Vec<Instruction>,
}

/// The full output of the compiler: the module code plus every function's code.
///
/// The functions are the module code object's `nested` children. Legacy
/// programs register them before module execution; checked programs bind
/// their definitions from module bytecode in source order.
#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    pub module: CodeObject,
    pub functions: Vec<Rc<CodeObject>>,
    /// Legacy scripts pre-register module functions; checked execution binds
    /// them when their `def` statement runs.
    pub hoist_functions: bool,
}

/// Render a code object as one line per instruction, CPython-dis style:
/// `   0  LOAD_CONST 0 (5)`. Index and, where meaningful, the operand's name
/// or value are shown for readability in golden tests.
pub fn disassemble(code: &CodeObject) -> String {
    let mut out = String::new();
    for (ip, instr) in code.instructions.iter().enumerate() {
        out.push_str(&format!("{ip:4}  {}\n", fmt_op(&instr.opcode, code)));
    }
    out
}

fn fmt_op(op: &Opcode, code: &CodeObject) -> String {
    match op {
        Opcode::LoadConst(i) => {
            format!(
                "LOAD_CONST {i} ({})",
                fmt_const(&code.constants[*i as usize])
            )
        }
        Opcode::LoadFast(i) => format!("LOAD_FAST {i} ({})", code.locals[*i as usize]),
        Opcode::StoreFast(i) => format!("STORE_FAST {i} ({})", code.locals[*i as usize]),
        Opcode::LoadGlobal(i) => format!("LOAD_GLOBAL {i} ({})", code.globals[*i as usize]),
        Opcode::StoreGlobal(i) => format!("STORE_GLOBAL {i} ({})", code.globals[*i as usize]),
        Opcode::ImportModule(i) => format!("IMPORT_MODULE {}", code.globals[*i as usize]),
        Opcode::ImportName(i) => format!("IMPORT_NAME {}", code.globals[*i as usize]),
        Opcode::PopTop => "POP_TOP".into(),
        Opcode::DupTop => "DUP_TOP".into(),
        Opcode::SwapTop => "SWAP_TOP".into(),
        Opcode::BinaryAdd => "BINARY_ADD".into(),
        Opcode::BinarySub => "BINARY_SUB".into(),
        Opcode::BinaryMul => "BINARY_MUL".into(),
        Opcode::BinaryDiv => "BINARY_DIV".into(),
        Opcode::BinaryMod => "BINARY_MOD".into(),
        Opcode::BinaryBitOr => "BINARY_BIT_OR".into(),
        Opcode::BinaryBitAnd => "BINARY_BIT_AND".into(),
        Opcode::BinaryBitXor => "BINARY_BIT_XOR".into(),
        Opcode::InPlaceSetSub => "INPLACE_SET_SUB".into(),
        Opcode::InPlaceAdd => "INPLACE_ADD".into(),
        Opcode::InPlaceSetOr => "INPLACE_SET_OR".into(),
        Opcode::InPlaceSetAnd => "INPLACE_SET_AND".into(),
        Opcode::InPlaceSetXor => "INPLACE_SET_XOR".into(),
        Opcode::UnaryNeg => "UNARY_NEG".into(),
        Opcode::UnaryNot => "UNARY_NOT".into(),
        Opcode::Compare(op) => format!("COMPARE_OP {op}"),
        Opcode::CompareKeepRight(op) => format!("COMPARE_KEEP_RIGHT {op}"),
        Opcode::Jump(t) => format!("JUMP {t}"),
        Opcode::JumpIfFalse(t) => format!("JUMP_IF_FALSE {t}"),
        Opcode::JumpIfTrue(t) => format!("JUMP_IF_TRUE {t}"),
        Opcode::CallFunction(n) => format!("CALL_FUNCTION {n}"),
        Opcode::CallChecked(i) => format!("CALL_CHECKED {i}"),
        Opcode::MakeClosure(i) => {
            format!("MAKE_CLOSURE {i} ({})", code.nested[*i as usize].name)
        }
        Opcode::MakeCheckedClosure(i, defaults) => {
            format!(
                "MAKE_CHECKED_CLOSURE {i} {defaults} ({})",
                code.nested[*i as usize].name
            )
        }
        Opcode::GetUpvalue(i) => {
            format!("GET_UPVALUE {i} ({})", code.upvalues[*i as usize].name)
        }
        Opcode::StoreUpvalue(i) => {
            format!("STORE_UPVALUE {i} ({})", code.upvalues[*i as usize].name)
        }
        Opcode::MakeList(n) => format!("MAKE_LIST {n}"),
        Opcode::MakeSet(n) => format!("MAKE_SET {n}"),
        Opcode::MakeDict(n) => format!("MAKE_DICT {n}"),
        Opcode::MakeTuple(n) => format!("MAKE_TUPLE {n}"),
        Opcode::UnpackSequence(n) => format!("UNPACK_SEQUENCE {n}"),
        Opcode::UnpackEx(before, after) => format!("UNPACK_EX {before} {after}"),
        Opcode::LoadSubscript => "LOAD_SUBSCRIPT".into(),
        Opcode::LoadSubscriptKeep => "LOAD_SUBSCRIPT_KEEP".into(),
        Opcode::StoreSubscript => "STORE_SUBSCRIPT".into(),
        Opcode::StoreSubscriptValueFirst => "STORE_SUBSCRIPT_VALUE_FIRST".into(),
        Opcode::LoadSlice => "LOAD_SLICE".into(),
        Opcode::StoreSlice => "STORE_SLICE".into(),
        Opcode::ListAppend => "LIST_APPEND".into(),
        Opcode::ListExtend => "LIST_EXTEND".into(),
        Opcode::SetAdd => "SET_ADD".into(),
        Opcode::CallSetMethod(method) => format!("CALL_SET_METHOD {method:?}"),
        Opcode::CallDictMethod(method, count) => format!("CALL_DICT_METHOD {method:?} {count}"),
        Opcode::GetIter => "GET_ITER".into(),
        Opcode::ForIter(target) => format!("FOR_ITER {target}"),
        Opcode::MakeClass(index, bases) => format!("MAKE_CLASS {index} {bases}"),
        Opcode::MakeProtocolClass(index, bases, runtime) => {
            format!("MAKE_PROTOCOL_CLASS {index} {bases} {runtime}")
        }
        Opcode::MakeTypedDictClass(index) => format!("MAKE_TYPED_DICT_CLASS {index}"),
        Opcode::MakeNamedTupleClass(index) => format!("MAKE_NAMED_TUPLE_CLASS {index}"),
        Opcode::MakeDataclassClass(index, bases, flags) => {
            format!("MAKE_DATACLASS_CLASS {index} {bases} {flags:?}")
        }
        Opcode::MakeEnumClass(index) => format!("MAKE_ENUM_CLASS {index}"),
        Opcode::BeginClassNamespace => "BEGIN_CLASS_NAMESPACE".into(),
        Opcode::LoadClassName(index) => format!("LOAD_CLASS_NAME {index}"),
        Opcode::StoreClassName(index) => format!("STORE_CLASS_NAME {index}"),
        Opcode::EndClassNamespace => "END_CLASS_NAMESPACE".into(),
        Opcode::Raise => "RAISE".into(),
        Opcode::RaiseCause => "RAISE_CAUSE".into(),
        Opcode::AssertFail => "ASSERT_FAIL".into(),
        Opcode::SetupExcept(target) => format!("SETUP_EXCEPT {target}"),
        Opcode::PopExcept => "POP_EXCEPT".into(),
        Opcode::ExceptionMatches(index) => format!("EXCEPTION_MATCHES {index}"),
        Opcode::LoadCurrentException => "LOAD_CURRENT_EXCEPTION".into(),
        Opcode::ClearException => "CLEAR_EXCEPTION".into(),
        Opcode::Reraise => "RERAISE".into(),
        Opcode::PushUnbound => "PUSH_UNBOUND".into(),
        Opcode::SetupFinally(target) => format!("SETUP_FINALLY {target}"),
        Opcode::PopFinally => "POP_FINALLY".into(),
        Opcode::EndFinally => "END_FINALLY".into(),
        Opcode::TransferJump(target) => format!("TRANSFER_JUMP {target}"),
        Opcode::SetupWith(target) => format!("SETUP_WITH {target}"),
        Opcode::LoadWithExit => "LOAD_WITH_EXIT".into(),
        Opcode::LoadPendingErrorType => "LOAD_PENDING_ERROR_TYPE".into(),
        Opcode::LoadPendingErrorValue => "LOAD_PENDING_ERROR_VALUE".into(),
        Opcode::FinishWith => "FINISH_WITH".into(),
        Opcode::LoadAttr(index) => format!("LOAD_ATTR {index}"),
        Opcode::StoreAttr(index) => format!("STORE_ATTR {index}"),
        Opcode::InitializeAttr(index) => format!("INITIALIZE_ATTR {index}"),
        Opcode::JumpIfLocalBound(slot, target) => format!("JUMP_IF_LOCAL_BOUND {slot} {target}"),
        Opcode::ReturnValue => "RETURN_VALUE".into(),
    }
}

fn fmt_const(c: &Constant) -> String {
    match c {
        Constant::Int(n) => n.to_string(),
        Constant::Float(x) => x.to_string(),
        Constant::Str(s) => format!("{s:?}"),
        Constant::Bool(b) => b.to_string(),
        Constant::None_ => "None".into(),
        Constant::Ellipsis => "Ellipsis".into(),
    }
}

impl fmt::Display for Constant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", fmt_const(self))
    }
}
