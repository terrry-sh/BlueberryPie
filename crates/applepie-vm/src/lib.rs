//! Stack-based virtual machine with a managed heap for ApplePie (P5, M2).
//!
//! Model (DESIGN_DOC.md, "M1 Detailed Design → VM / Object model v1", and
//! M2.md, "VM and Heap Work"): a single value stack plus a heap-allocated
//! frame stack; the fetch-decode-execute loop is a `match` over the opcode
//! enum. Frames live on the Rust heap (`Vec`), so recursion is bounded by
//! memory, not the host stack — the VM enforces its own recursion limit
//! ([`MAX_RECURSION_DEPTH`]).
//!
//! M2 replaces `Object` v1 with a single [`Value`] enum whose heap-backed
//! values are referenced through the opaque [`GcRef`] handle. Strings live in
//! the VM-owned [`Heap`]; every other value is immediate. The collector is a
//! stop-the-world mark-and-sweep that runs at allocation safe points
//! (`LOAD_CONST` of a string, string `+`, `MAKE_CLOSURE`) with the operand
//! stack, frame locals, the globals map, and the open-upvalue list as roots.
//! Formatting of heap values goes through the heap — there is no `Display`
//! for [`Value`] that bypasses it.
//!
//! M3 (see M3.md): closures are heap [`Object::Closure`]s referencing
//! [`Object::Upvalue`]s. An open upvalue points at `(frame_index, slot)`;
//! frames are LIFO, so while a closure's frame is alive the frame its
//! upvalues point at keeps its index. Frames close their open upvalues on
//! exit (return, implicit end, error reset), copying the slot value into the
//! closed payload. `MAKE_CLOSURE` with no upvalues pushes a plain
//! [`Value::Function`]; otherwise it find-or-creates an open upvalue per
//! descriptor so closures sharing a cell observe shared mutations.

#![forbid(unsafe_code)]

use indexmap::{IndexMap, IndexSet};
use num_bigint::BigInt;
use num_traits::{FromPrimitive, ToPrimitive, Zero};
use std::collections::HashMap;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use applepie_ast::CmpOp;
use applepie_bytecode::{
    CallArgKind, CodeObject, Constant, DictMethod, Instruction, Opcode, ParamKind, ParamSignature,
    Program, SetMethod, UpvalueKind,
};
use applepie_token::Span;

/// Maximum call-stack depth before a function call raises `RecursionError`.
pub const MAX_RECURSION_DEPTH: usize = 1000;

/// Floor for the next-GC threshold, so tiny programs don't collect on every
/// allocation (M2.md, "Collector").
const MIN_GC_THRESHOLD: usize = 1024;

mod dataclass;
mod project;
pub use project::ProjectVmError;

/// Opaque handle to a heap-allocated object. Only the VM/heap internals may
/// construct or dereference one; code outside cannot fabricate pointers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GcRef(u32);

/// A heap-allocated object. Strings are the first kind; M3 adds closures and
/// upvalues (see HEAP_GC.md and M3.md); M5 adds lists and dicts.
#[derive(Debug, Clone, PartialEq)]
pub enum Object {
    String(String),
    /// A list (M5): elements in order, possibly holding heap references.
    List(Vec<Value>),
    /// An immutable tuple (M6): elements in order, possibly holding heap
    /// references. Readable via `subscript_get`; stores raise `TypeError`.
    Tuple(Vec<Value>),
    /// A dict (M5): key/value pairs keyed by a hashable [`KeyRep`].
    Dict(IndexMap<KeyRep, Value>),
    /// Hashable values with Python set equality; keys own their contents.
    Set(IndexSet<KeyRep>),
    /// A checked `for` iterator. Its source remains a GC root, and list
    /// length is inspected on each step so appends can be observed.
    Iterator {
        source: Value,
        cursor: usize,
        dict_len: Option<usize>,
    },
    /// A function closure: its code plus the captured upvalue cells. Created
    /// by `MAKE_CLOSURE` with at least one upvalue.
    Closure {
        code: Rc<CodeObject>,
        upvalues: Vec<GcRef>,
        defaults: Vec<Option<Value>>,
        namespace: Option<GcRef>,
    },
    Module {
        name: String,
        globals: HashMap<String, Value>,
    },
    Class {
        name: String,
        bases: Vec<GcRef>,
        attrs: IndexMap<String, Value>,
        typed_dict: bool,
        named_tuple_fields: Option<Vec<String>>,
        dataclass_fields: Option<Vec<String>>,
        dataclass_flags: Option<applepie_bytecode::DataclassFlags>,
        dataclass_schema: Vec<applepie_bytecode::DataclassField>,
        protocol: Option<Box<ProtocolMembers>>,
        enum_class: bool,
    },
    Instance {
        class: GcRef,
        attrs: IndexMap<String, Value>,
    },
    BoundMethod {
        receiver: GcRef,
        callable: Value,
    },
    EnumMember {
        class: GcRef,
        name: String,
        value: Value,
    },
    Exception {
        class: &'static str,
        message: String,
        cause: Option<Box<VmError>>,
        suppress_context: bool,
        span: Span,
    },
    /// A captured cell. Open: `(frame_index, slot)` of the live frame whose
    /// local slot holds the value. Closed: the value copied out on frame exit.
    Upvalue {
        open: Option<(usize, u16)>,
        closed: Value,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProtocolMembers {
    members: IndexMap<String, bool>,
    runtime_checkable: bool,
}

/// A hashable dict key (M5): an owned, immutable value. Strings are owned by
/// the key (not a heap ref), so GC has nothing to trace in keys. Floats are
/// stored as their bit pattern. Equality and hashing unify equal numeric
/// values while retaining the first key's representation for iteration.
#[derive(Debug, Clone)]
pub enum KeyRep {
    Int(i64),
    BigInt(BigInt),
    Float(u64),
    Bool(bool),
    Str(String),
    /// A tuple key (M6): owns its element keys, so GC has nothing to trace.
    Tuple(Vec<KeyRep>),
}

impl KeyRep {
    fn integer(&self) -> Option<BigInt> {
        match self {
            Self::Int(value) => Some(BigInt::from(*value)),
            Self::BigInt(value) => Some(value.clone()),
            Self::Bool(value) => Some(BigInt::from(u8::from(*value))),
            Self::Float(bits) => {
                let value = f64::from_bits(*bits);
                (value.is_finite() && value.fract() == 0.0)
                    .then(|| BigInt::from_f64(value))
                    .flatten()
            }
            _ => None,
        }
    }
}

impl PartialEq for KeyRep {
    fn eq(&self, other: &Self) -> bool {
        if let (Some(left), Some(right)) = (self.integer(), other.integer()) {
            return left == right;
        }
        match (self, other) {
            (Self::Float(left), Self::Float(right)) => left == right,
            (Self::Str(left), Self::Str(right)) => left == right,
            (Self::Tuple(left), Self::Tuple(right)) => left == right,
            _ => false,
        }
    }
}

impl Eq for KeyRep {}

impl Hash for KeyRep {
    fn hash<H: Hasher>(&self, state: &mut H) {
        if let Some(integer) = self.integer() {
            0u8.hash(state);
            integer.hash(state);
            return;
        }
        match self {
            Self::Float(bits) => {
                1u8.hash(state);
                bits.hash(state);
            }
            Self::Str(value) => {
                2u8.hash(state);
                value.hash(state);
            }
            Self::Tuple(items) => {
                3u8.hash(state);
                items.hash(state);
            }
            _ => unreachable!("integer keys returned above"),
        }
    }
}

/// The M2 runtime value model: immediates plus heap references.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// Internal checked-frame slot state, never a Python value.
    Unbound,
    Ellipsis,
    Int(i64),
    BigInt(BigInt),
    Float(f64),
    Bool(bool),
    None_,
    /// A heap-allocated object ([`Object`]).
    Obj(GcRef),
    /// A compiled user function (`def`).
    Function(Rc<CodeObject>),
    Builtin(Builtin),
}

impl Value {
    /// Python truthiness. Heap-backed values are resolved through the heap,
    /// so this takes `&Heap`.
    pub fn is_truthy(&self, heap: &Heap) -> bool {
        match self {
            Value::Unbound => false,
            Value::Ellipsis => true,
            Value::None_ => false,
            Value::Bool(b) => *b,
            Value::Int(n) => *n != 0,
            Value::BigInt(n) => !n.is_zero(),
            Value::Float(x) => *x != 0.0,
            Value::Obj(r) => match heap.get(*r) {
                Object::String(s) => !s.is_empty(),
                Object::List(elements) => !elements.is_empty(),
                Object::Tuple(elements) => !elements.is_empty(),
                Object::Dict(entries) => !entries.is_empty(),
                Object::Set(entries) => !entries.is_empty(),
                Object::Iterator { .. } => true,
                Object::Closure { .. } | Object::Module { .. } => true,
                Object::Upvalue { .. } => true,
                Object::Class { .. } | Object::Instance { .. } | Object::BoundMethod { .. } => true,
                Object::EnumMember { .. } => true,
                Object::Exception { .. } => true,
            },
            Value::Function(_) | Value::Builtin(_) => true,
        }
    }
}

/// The built-in functions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Builtin {
    Print,
    Repr,
    HasAttr,
    IsInstance,
    RuntimeType(&'static str),
    Dataclass(DataclassMethod),
    Len,
    Set,
    Exception(&'static str),
    /// `push(lst, v)` — append `v` to list `lst`, returning `None` (M5).
    Push,
    /// `pop(lst)` — remove and return the last element of `lst` (M5).
    Pop,
    /// `get(d, k)` — the value for key `k` in dict `d`, or `None` (M5).
    Get,
    /// `has(c, x)` — `True`/`False` membership (list/dict/str) (M5).
    Has,
    /// `keys(c)` — list of keys for a dict, or the list itself (M5).
    Keys,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataclassMethod {
    Repr,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Hash,
    FrozenSetAttr,
}

impl fmt::Display for Builtin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Builtin::Print => write!(f, "print"),
            Builtin::Repr => write!(f, "repr"),
            Builtin::HasAttr => write!(f, "hasattr"),
            Builtin::IsInstance => write!(f, "isinstance"),
            Builtin::RuntimeType(name) => write!(f, "{name}"),
            Builtin::Dataclass(method) => write!(f, "dataclass.{method:?}"),
            Builtin::Len => write!(f, "len"),
            Builtin::Set => write!(f, "set"),
            Builtin::Exception(name) => write!(f, "{name}"),
            Builtin::Push => write!(f, "push"),
            Builtin::Pop => write!(f, "pop"),
            Builtin::Get => write!(f, "get"),
            Builtin::Has => write!(f, "has"),
            Builtin::Keys => write!(f, "keys"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VmErrorKind {
    UnboundLocalError {
        name: String,
    },
    NameError {
        name: String,
    },
    TypeError {
        message: String,
    },
    AttributeError {
        message: String,
    },
    Raised {
        class: &'static str,
        message: String,
        cause: Option<Box<VmError>>,
        suppress_context: bool,
    },
    ZeroDivisionError,
    OverflowError {
        message: String,
    },
    RecursionError,
    IndexError {
        message: String,
    },
    KeyError {
        message: String,
    },
    /// Unpacking length mismatch (M6), e.g. `a, b = 1, 2, 3`.
    ValueError {
        message: String,
    },
    RuntimeError {
        message: String,
    },
    /// A test-harness resource limit. This is never delivered to Python handlers.
    InstructionLimit,
    OutputLimit,
}

/// A runtime error raised by the VM, with the span of the offending
/// instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VmError {
    pub kind: VmErrorKind,
    pub span: Span,
}

impl fmt::Display for VmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kind {
            VmErrorKind::UnboundLocalError { name } => {
                write!(f, "UnboundLocalError: local variable '{name}' is not bound")
            }
            VmErrorKind::NameError { name } => {
                write!(f, "NameError: name '{name}' is not defined")
            }
            VmErrorKind::TypeError { message } => write!(f, "TypeError: {message}"),
            VmErrorKind::AttributeError { message } => write!(f, "AttributeError: {message}"),
            VmErrorKind::Raised { class, message, .. } => write!(f, "{class}: {message}"),
            VmErrorKind::ZeroDivisionError => write!(f, "ZeroDivisionError: division by zero"),
            VmErrorKind::OverflowError { message } => write!(f, "OverflowError: {message}"),
            VmErrorKind::RecursionError => {
                write!(f, "RecursionError: maximum recursion depth exceeded")
            }
            VmErrorKind::IndexError { message } => write!(f, "IndexError: {message}"),
            VmErrorKind::KeyError { message } => write!(f, "KeyError: {message}"),
            VmErrorKind::ValueError { message } => write!(f, "ValueError: {message}"),
            VmErrorKind::RuntimeError { message } => write!(f, "RuntimeError: {message}"),
            VmErrorKind::InstructionLimit => write!(f, "instruction limit exceeded"),
            VmErrorKind::OutputLimit => write!(f, "output limit exceeded"),
        }
    }
}

impl VmError {
    pub fn class(&self) -> &'static str {
        match &self.kind {
            VmErrorKind::UnboundLocalError { .. } => "UnboundLocalError",
            VmErrorKind::NameError { .. } => "NameError",
            VmErrorKind::TypeError { .. } => "TypeError",
            VmErrorKind::AttributeError { .. } => "AttributeError",
            VmErrorKind::Raised { class, .. } => class,
            VmErrorKind::ZeroDivisionError => "ZeroDivisionError",
            VmErrorKind::OverflowError { .. } => "OverflowError",
            VmErrorKind::RecursionError => "RecursionError",
            VmErrorKind::IndexError { .. } => "IndexError",
            VmErrorKind::KeyError { .. } => "KeyError",
            VmErrorKind::ValueError { .. } => "ValueError",
            VmErrorKind::RuntimeError { .. } => "RuntimeError",
            VmErrorKind::InstructionLimit | VmErrorKind::OutputLimit => "HarnessLimit",
        }
    }

    fn message(&self) -> String {
        self.to_string()
            .split_once(": ")
            .map_or_else(String::new, |(_, message)| message.to_owned())
    }

    fn cause(&self) -> (Option<Box<VmError>>, bool) {
        match &self.kind {
            VmErrorKind::Raised {
                cause,
                suppress_context,
                ..
            } => (cause.clone(), *suppress_context),
            _ => (None, false),
        }
    }
}

#[derive(Debug)]
struct Frame {
    code: Rc<CodeObject>,
    ip: usize,
    stack_base: usize,
    locals: Vec<Value>,
    /// The executing closure's upvalue cells (a plain function's is empty).
    upvalues: Vec<GcRef>,
    /// The module frame returns no value; every other frame implicitly
    /// returns `None` when its instruction stream is exhausted.
    is_module: bool,
    namespace: Option<GcRef>,
    /// Whether a module import returns the module when initialization ends.
    /// Parent package initialization retries the original import instead.
    importing: Option<bool>,
    pending_instance: Option<Value>,
    class_namespaces: Vec<GcRef>,
    handlers: Vec<ExceptionHandler>,
    active_exceptions: Vec<LocatedError>,
    pending_return: Option<Value>,
    pending_jump: Option<usize>,
    pending_error: Option<LocatedError>,
    contexts: Vec<Value>,
}

#[derive(Debug)]
struct LocatedError {
    error: VmError,
    module: Option<String>,
}

#[derive(Debug, Clone, Copy)]
struct ExceptionHandler {
    start: usize,
    target: usize,
    stack_len: usize,
    is_finally: bool,
}

#[derive(Debug)]
struct HeapSlot {
    marked: bool,
    object: Object,
}

fn object_size(object: &Object) -> usize {
    match object {
        Object::String(s) => s.len().max(1),
        Object::List(elements) => elements.len() * 8 + 8,
        Object::Tuple(elements) => elements.len() * 8 + 8,
        Object::Dict(entries) => entries.len() * 24 + 16,
        Object::Set(entries) => entries.len() * 16 + 16,
        Object::Iterator { .. } => 24,
        Object::Closure {
            upvalues, defaults, ..
        } => upvalues.len() * 4 + defaults.len() * 8 + 1,
        Object::Module { name, globals } => name.len() + globals.len() * 32 + 16,
        Object::Upvalue { .. } => 1,
        Object::Class {
            bases,
            attrs,
            dataclass_fields,
            dataclass_schema,
            protocol,
            ..
        } => {
            bases.len() * 4
                + attrs.len() * 32
                + dataclass_fields
                    .as_ref()
                    .map_or(0, |fields| fields.iter().map(String::len).sum())
                + dataclass_schema
                    .iter()
                    .map(|field| field.name.len() + 16)
                    .sum::<usize>()
                + protocol.as_ref().map_or(0, |info| info.members.len() * 32)
                + 32
        }
        Object::Instance { attrs, .. } => attrs.len() * 32 + 16,
        Object::BoundMethod { .. } => 16,
        Object::EnumMember { name, .. } => name.len() + 16,
        Object::Exception { message, .. } => message.len() + 16,
    }
}

/// The VM's managed heap: a non-moving, non-compacting arena of [`Object`]s
/// with a mark-and-sweep collector.
#[derive(Debug)]
pub struct Heap {
    objects: Vec<HeapSlot>,
    free_list: Vec<u32>,
    bytes_allocated: usize,
    next_gc_threshold: usize,
    force_collection: bool,
}

impl Heap {
    pub fn new() -> Self {
        Heap {
            objects: Vec::new(),
            free_list: Vec::new(),
            bytes_allocated: 0,
            next_gc_threshold: MIN_GC_THRESHOLD,
            force_collection: false,
        }
    }

    /// Allocate a new string, reusing a swept slot when one is available.
    pub fn alloc_string(&mut self, value: String) -> GcRef {
        self.alloc_object(Object::String(value))
    }

    /// Allocate any heap object, reusing a swept slot when one is available.
    pub fn alloc_object(&mut self, object: Object) -> GcRef {
        let index = match self.free_list.pop() {
            Some(i) => {
                self.objects[i as usize].object = object;
                i
            }
            None => {
                let i = self.objects.len() as u32;
                self.objects.push(HeapSlot {
                    marked: false,
                    object,
                });
                i
            }
        };
        self.bytes_allocated += object_size(&self.objects[index as usize].object);
        GcRef(index)
    }

    /// Borrow a heap object by reference. `GcRef`s are opaque and only come
    /// from [`Heap::alloc_string`], so an invalid reference is a caller bug.
    pub fn get(&self, reference: GcRef) -> &Object {
        &self.objects[reference.0 as usize].object
    }

    /// Mutably borrow a heap object.
    pub fn get_mut(&mut self, reference: GcRef) -> &mut Object {
        &mut self.objects[reference.0 as usize].object
    }

    /// Whether the next string allocation should trigger a collection.
    pub fn should_collect(&self) -> bool {
        self.force_collection || self.bytes_allocated >= self.next_gc_threshold
    }

    /// Stop-the-world mark-and-sweep. `roots` are the live [`Value`]s at the
    /// collection point (operand stack, frame locals, globals, open
    /// upvalues); reachable objects are kept, everything else returns to the
    /// free list. The next threshold is derived from the surviving size
    /// (~2×, with a floor).
    pub fn collect(&mut self, roots: impl Iterator<Item = Value>) {
        // Mark from the roots, tracing children. Every object kind must
        // enumerate its children so none can silently skip tracing (M2.md,
        // "Collector"; M3.md, "VM Changes"): closures trace their upvalue
        // cells; a closed upvalue traces its value; an open one traces
        // nothing (its frame roots the slot).
        let mut mark_stack: Vec<GcRef> = Vec::new();
        for v in roots {
            if let Value::Obj(r) = v {
                mark_stack.push(r);
            }
        }
        while let Some(r) = mark_stack.pop() {
            let slot = &mut self.objects[r.0 as usize];
            if slot.marked {
                continue;
            }
            slot.marked = true;
            match &slot.object {
                Object::String(_) => {}
                Object::List(elements) => {
                    mark_stack.extend(elements.iter().filter_map(|v| match v {
                        Value::Obj(r) => Some(*r),
                        _ => None,
                    }));
                }
                Object::Tuple(elements) => {
                    mark_stack.extend(elements.iter().filter_map(|v| match v {
                        Value::Obj(r) => Some(*r),
                        _ => None,
                    }));
                }
                Object::Dict(entries) => {
                    mark_stack.extend(entries.values().filter_map(|v| match v {
                        Value::Obj(r) => Some(*r),
                        _ => None,
                    }));
                }
                Object::Set(_) => {}
                Object::Iterator {
                    source: Value::Obj(source),
                    ..
                } => mark_stack.push(*source),
                Object::Iterator { .. } => {}
                Object::Closure {
                    upvalues,
                    defaults,
                    namespace,
                    ..
                } => {
                    mark_stack.extend(namespace);
                    mark_stack.extend(upvalues.iter().copied());
                    mark_stack.extend(defaults.iter().flatten().filter_map(|value| match value {
                        Value::Obj(reference) => Some(*reference),
                        _ => None,
                    }));
                }
                Object::Module { globals, .. } => {
                    mark_stack.extend(globals.values().filter_map(|value| match value {
                        Value::Obj(reference) => Some(*reference),
                        _ => None,
                    }));
                }
                Object::Upvalue { open: None, closed } => {
                    if let Value::Obj(r) = closed {
                        mark_stack.push(*r);
                    }
                }
                Object::Upvalue { open: Some(_), .. } => {}
                Object::Class { bases, attrs, .. } => {
                    mark_stack.extend(bases.iter().copied());
                    mark_stack.extend(attrs.values().filter_map(|value| match value {
                        Value::Obj(r) => Some(*r),
                        _ => None,
                    }));
                }
                Object::Instance { class, attrs } => {
                    mark_stack.push(*class);
                    mark_stack.extend(attrs.values().filter_map(|value| match value {
                        Value::Obj(r) => Some(*r),
                        _ => None,
                    }));
                }
                Object::BoundMethod { receiver, callable } => {
                    mark_stack.push(*receiver);
                    if let Value::Obj(r) = callable {
                        mark_stack.push(*r);
                    }
                }
                Object::EnumMember { class, value, .. } => {
                    mark_stack.push(*class);
                    if let Value::Obj(reference) = value {
                        mark_stack.push(*reference);
                    }
                }
                Object::Exception { .. } => {}
            }
        }

        // Sweep unmarked slots into the free list; clear marks on survivors.
        self.free_list.clear();
        let mut live_bytes = 0usize;
        for (i, slot) in self.objects.iter_mut().enumerate() {
            if slot.marked {
                slot.marked = false;
                live_bytes += object_size(&slot.object);
            } else {
                slot.marked = false;
                self.free_list.push(i as u32);
            }
        }
        self.bytes_allocated = live_bytes;
        self.next_gc_threshold = (live_bytes * 2).max(MIN_GC_THRESHOLD);
    }
}

impl Default for Heap {
    fn default() -> Self {
        Self::new()
    }
}

/// Budgets for VM instructions and captured output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExecutionLimits {
    pub instructions: u64,
    pub output_bytes: usize,
}

/// The virtual machine.
#[derive(Debug)]
pub struct Vm {
    stack: Vec<Value>,
    frames: Vec<Frame>,
    globals: HashMap<String, Value>,
    builtins: HashMap<String, Value>,
    project: Option<project::Modules>,
    heap: Heap,
    /// Open upvalue cells, referenced by live frames. Rooted so the collector
    /// keeps them (and the frames' slots stay authoritative).
    open_upvalues: Vec<GcRef>,
    output: String,
    limits: Option<(u64, usize)>,
    instructions_executed: u64,
}

impl Vm {
    /// Create a fresh VM whose host limits bypass Python exception handlers.
    pub fn with_execution_limits(limits: ExecutionLimits) -> Self {
        let mut vm = Self::new();
        vm.limits = Some((limits.instructions, limits.output_bytes));
        vm
    }

    /// A fresh VM with the built-ins (`print`, `len`) seeded and an empty
    /// heap. Functions are registered separately via [`Vm::register_functions`]
    /// (or implicitly by [`Vm::run_module`]).
    pub fn new() -> Self {
        let mut globals = HashMap::new();
        globals.insert("print".into(), Value::Builtin(Builtin::Print));
        globals.insert("len".into(), Value::Builtin(Builtin::Len));
        globals.insert("repr".into(), Value::Builtin(Builtin::Repr));
        globals.insert("hasattr".into(), Value::Builtin(Builtin::HasAttr));
        globals.insert("isinstance".into(), Value::Builtin(Builtin::IsInstance));
        for name in ["int", "bool", "float", "str"] {
            globals.insert(name.into(), Value::Builtin(Builtin::RuntimeType(name)));
        }
        globals.insert("set".into(), Value::Builtin(Builtin::Set));
        for name in [
            "Exception",
            "ValueError",
            "TypeError",
            "RuntimeError",
            "KeyError",
            "IndexError",
            "AssertionError",
            "ZeroDivisionError",
        ] {
            globals.insert(name.into(), Value::Builtin(Builtin::Exception(name)));
        }
        globals.insert("push".into(), Value::Builtin(Builtin::Push));
        globals.insert("pop".into(), Value::Builtin(Builtin::Pop));
        globals.insert("get".into(), Value::Builtin(Builtin::Get));
        globals.insert("has".into(), Value::Builtin(Builtin::Has));
        globals.insert("keys".into(), Value::Builtin(Builtin::Keys));
        globals.insert(
            applepie_ast::INTRINSIC_LEN.into(),
            Value::Builtin(Builtin::Len),
        );
        globals.insert(
            applepie_ast::INTRINSIC_KEYS.into(),
            Value::Builtin(Builtin::Keys),
        );
        Vm {
            stack: Vec::new(),
            frames: Vec::new(),
            globals: HashMap::new(),
            builtins: globals,
            project: None,
            heap: Heap::new(),
            open_upvalues: Vec::new(),
            output: String::new(),
            limits: None,
            instructions_executed: 0,
        }
    }

    /// Register a program's hoisted functions as globals. Idempotent: a name
    /// that already has a global keeps the first one (M1's `def`-hoisting
    /// semantics).
    pub fn register_functions(&mut self, program: &Program) {
        for f in &program.functions {
            if !self.builtins.contains_key(&f.name) {
                self.globals
                    .entry(f.name.clone())
                    .or_insert_with(|| Value::Function(f.clone()));
            }
        }
    }

    /// Everything `print` has emitted since the VM was created.
    /// Names of the globals currently bound in the VM (builtins, assigned
    /// module names, and registered functions). The REPL feeds these to the
    /// analyser as predeclared bindings for the next command.
    pub fn global_names(&self) -> impl Iterator<Item = &str> {
        self.globals
            .keys()
            .chain(
                self.builtins
                    .keys()
                    .filter(|name| !self.globals.contains_key(*name)),
            )
            .map(String::as_str)
    }

    pub fn output(&self) -> &str {
        &self.output
    }

    /// Bound execution for the functional harness. Normal VM use remains unbounded.
    pub fn set_test_limits(&mut self, instructions: u64, output_bytes: usize) {
        self.limits = Some((instructions, output_bytes));
        self.instructions_executed = 0;
    }

    /// Force collection at each existing allocation safe point for a test run.
    pub fn set_test_force_gc(&mut self) {
        self.heap.force_collection = true;
    }

    /// Drain everything `print` has emitted, clearing the buffer. The REPL
    /// uses this to flush output per command.
    pub fn take_output(&mut self) -> String {
        std::mem::take(&mut self.output)
    }

    /// Register a program's functions and execute its module code until the
    /// module frame is exhausted. Safe to call repeatedly on the same VM
    /// (the REPL): globals and functions persist between calls.
    pub fn run_module(&mut self, program: &Program) -> Result<(), VmError> {
        self.run_module_from(program, 0)
    }

    /// Start at a top-level statement boundary in a compiled session.
    pub fn run_module_from(&mut self, program: &Program, entry: usize) -> Result<(), VmError> {
        if program.hoist_functions {
            self.register_functions(program);
        }
        self.push_module(Rc::new(program.module.clone()), None, None);
        self.frames.last_mut().expect("module frame").ip = entry;
        self.run_loop(0)
    }

    fn push_module(
        &mut self,
        code: Rc<CodeObject>,
        namespace: Option<GcRef>,
        importing: Option<bool>,
    ) {
        self.frames.push(Frame {
            code,
            ip: 0,
            stack_base: self.stack.len(),
            locals: Vec::new(),
            upvalues: Vec::new(),
            is_module: true,
            namespace,
            importing,
            pending_instance: None,
            class_namespaces: Vec::new(),
            handlers: Vec::new(),
            active_exceptions: Vec::new(),
            pending_return: None,
            pending_jump: None,
            pending_error: None,
            contexts: Vec::new(),
        });
    }

    /// Call a top-level function by name, returning its result. Used by tests
    /// and (in P6) the CLI when invoking a script's entry points.
    pub fn call_function(&mut self, name: &str, args: Vec<Value>) -> Result<Value, VmError> {
        let callee = self
            .globals
            .get(name)
            .or_else(|| self.builtins.get(name))
            .cloned()
            .ok_or_else(|| VmError {
                kind: VmErrorKind::NameError {
                    name: name.to_string(),
                },
                span: Span::new(0, 0, 0),
            })?;
        let frames_before = self.frames.len();
        self.call(callee, args, Span::new(0, 0, 0))?;
        self.run_loop(frames_before)?;
        Ok(self.stack.pop().expect("stack underflow: call result"))
    }

    fn run_loop(&mut self, stop_when_frames: usize) -> Result<(), VmError> {
        let result = self.run_loop_inner(stop_when_frames);
        // An error leaves the interpreter mid-command; reset it so a later
        // `run_module` (REPL) starts clean. Open upvalues close first, copying
        // their frame's current slot value, so the cells keep their last
        // value once the frames are gone. Output already printed survives.
        if result.is_err() {
            for r in self.open_upvalues.drain(..) {
                let open = matches!(self.heap.get(r), Object::Upvalue { open: Some(_), .. });
                if open {
                    let v = match self.heap.get(r) {
                        Object::Upvalue {
                            open: Some((fi, slot)),
                            ..
                        } => self.frames[*fi].locals[*slot as usize].clone(),
                        _ => Value::None_,
                    };
                    if let Object::Upvalue { open, closed } = self.heap.get_mut(r) {
                        *open = None;
                        *closed = v;
                    }
                }
            }
            self.frames.clear();
            self.stack.clear();
        }
        result
    }

    fn run_loop_inner(&mut self, stop_when_frames: usize) -> Result<(), VmError> {
        loop {
            if self.frames.len() <= stop_when_frames {
                return Ok(());
            }
            let done = {
                let top = self.frames.last().unwrap();
                top.ip >= top.code.instructions.len()
            };
            if done {
                // Function streams end implicitly (return None); the module
                // stream just ends. Either way the frame's open upvalues close
                // before it is discarded (M3.md, "VM Changes").
                let is_module = self.frames.last().unwrap().is_module;
                let frame_idx = self.frames.len() - 1;
                self.close_upvalues_for_frame(frame_idx);
                let frame = self.frames.pop().unwrap();
                self.stack.truncate(frame.stack_base);
                if let Some(yield_module) = frame.importing {
                    let namespace = frame.namespace.expect("imported module has a namespace");
                    self.finish_import(namespace);
                    if yield_module {
                        self.stack.push(Value::Obj(namespace));
                    }
                } else if !is_module {
                    self.stack
                        .push(frame.pending_instance.unwrap_or(Value::None_));
                }
                continue;
            }
            if let Some((max_instructions, _)) = self.limits {
                if self.instructions_executed >= max_instructions {
                    let span = self.frames.last().unwrap().code.instructions
                        [self.frames.last().unwrap().ip]
                        .span;
                    let error = VmError {
                        kind: VmErrorKind::InstructionLimit,
                        span,
                    };
                    return Err(self.locate_error(error).error);
                }
                self.instructions_executed += 1;
            }
            let instr = {
                let top = self.frames.last().unwrap();
                top.code.instructions[top.ip].clone()
            };
            self.frames.last_mut().unwrap().ip += 1;
            if let Err(error) = self.exec(&instr) {
                let error = self.locate_error(error);
                if matches!(
                    error.error.kind,
                    VmErrorKind::InstructionLimit | VmErrorKind::OutputLimit
                ) {
                    return Err(error.error);
                }
                self.route_exception(error)?;
            }
        }
    }

    fn route_exception(&mut self, error: LocatedError) -> Result<(), VmError> {
        while let Some(index) = self.frames.len().checked_sub(1) {
            self.frames[index].pending_return = None;
            self.frames[index].pending_jump = None;
            self.frames[index].pending_error = None;
            if let Some(handler) = self.frames[index].handlers.pop() {
                self.stack.truncate(handler.stack_len);
                let frame = &mut self.frames[index];
                if handler.is_finally {
                    frame.pending_error = Some(error);
                } else {
                    frame.active_exceptions.push(error);
                }
                frame.ip = handler.target;
                return Ok(());
            }
            self.close_upvalues_for_frame(index);
            let frame = self.frames.pop().unwrap();
            self.stack.truncate(frame.stack_base);
            if frame.importing.is_some() {
                self.fail_import(frame.namespace.expect("imported module has a namespace"));
            }
        }
        Err(error.error)
    }

    fn complete_return(&mut self, value: Value) {
        let index = self.frames.len() - 1;
        if let Some(position) = self.frames[index]
            .handlers
            .iter()
            .rposition(|handler| handler.is_finally)
        {
            let handler = self.frames[index].handlers[position];
            self.frames[index].handlers.truncate(position);
            self.frames[index].pending_error = None;
            self.frames[index].pending_jump = None;
            self.frames[index].pending_return = Some(value);
            self.stack.truncate(handler.stack_len);
            self.frames[index].ip = handler.target;
            return;
        }
        self.close_upvalues_for_frame(index);
        let frame = self.frames.pop().unwrap();
        self.stack.truncate(frame.stack_base);
        self.stack.push(frame.pending_instance.unwrap_or(value));
    }

    fn transfer_jump(&mut self, target: usize) {
        let index = self.frames.len() - 1;
        let leaving_finally = self.frames[index].handlers.iter().rposition(|handler| {
            handler.is_finally && !(handler.start..handler.target).contains(&target)
        });
        if let Some(position) = leaving_finally {
            let handler = self.frames[index].handlers[position];
            self.frames[index].handlers.truncate(position);
            self.frames[index].pending_error = None;
            self.frames[index].pending_return = None;
            self.frames[index].pending_jump = Some(target);
            self.stack.truncate(handler.stack_len);
            self.frames[index].ip = handler.target;
            return;
        }
        self.frames[index]
            .handlers
            .retain(|handler| (handler.start..handler.target).contains(&target));
        self.frames[index].ip = target;
    }

    fn cur_code(&self) -> Rc<CodeObject> {
        self.frames.last().unwrap().code.clone()
    }

    fn pop(&mut self) -> Value {
        self.stack.pop().expect("stack underflow")
    }

    fn pop_args(&mut self, n: u8) -> Vec<Value> {
        let mut args = Vec::with_capacity(n as usize);
        for _ in 0..n {
            args.push(self.pop());
        }
        args.reverse();
        args
    }

    /// The live values at the current point: operand stack, every frame's
    /// locals, the globals map, and the open upvalue cells (M2.md, "Roots";
    /// M3.md, "VM Changes").
    fn roots(&self) -> Vec<Value> {
        let mut roots = Vec::new();
        roots.extend(self.stack.iter().cloned());
        for f in &self.frames {
            roots.extend(f.namespace.map(Value::Obj));
            roots.extend(f.locals.iter().cloned());
            roots.extend(f.upvalues.iter().copied().map(Value::Obj));
            roots.extend(f.pending_instance.iter().cloned());
            roots.extend(f.pending_return.iter().cloned());
            roots.extend(f.class_namespaces.iter().copied().map(Value::Obj));
            roots.extend(f.contexts.iter().cloned());
        }
        roots.extend(self.globals.values().cloned());
        if let Some(project) = &self.project {
            roots.extend(project.roots());
        }
        roots.extend(self.open_upvalues.iter().map(|r| Value::Obj(*r)));
        roots
    }

    /// Collect garbage with the current live values as roots. Called at
    /// string-allocation safe points.
    fn collect_garbage(&mut self) {
        let roots = self.roots();
        self.heap.collect(roots.into_iter());
    }

    fn value_truthy(&self, v: &Value) -> bool {
        v.is_truthy(&self.heap)
    }

    fn exec(&mut self, instr: &Instruction) -> Result<(), VmError> {
        let span = instr.span;
        match instr.opcode {
            Opcode::LoadConst(i) => {
                let c = &self.cur_code().constants[i as usize];
                let v = match c {
                    Constant::Int(n) => Value::Int(*n),
                    Constant::Float(x) => Value::Float(*x),
                    Constant::Bool(b) => Value::Bool(*b),
                    Constant::None_ => Value::None_,
                    Constant::Ellipsis => Value::Ellipsis,
                    Constant::Str(s) => Value::Obj(self.heap.alloc_string(s.clone())),
                };
                // The value is on the stack before the safe-point check, so a
                // fresh string is already rooted when the collector runs.
                self.stack.push(v);
                if self.heap.should_collect() {
                    self.collect_garbage();
                }
            }
            Opcode::LoadFast(i) => {
                let v = self.frames.last().unwrap().locals[i as usize].clone();
                if matches!(v, Value::Unbound) {
                    return Err(VmError {
                        kind: VmErrorKind::UnboundLocalError {
                            name: self.cur_code().locals[i as usize].clone(),
                        },
                        span,
                    });
                }
                self.stack.push(v);
            }
            Opcode::StoreFast(i) => {
                let v = self.pop();
                self.frames.last_mut().unwrap().locals[i as usize] = v;
            }
            Opcode::LoadGlobal(i) => {
                let name = self.cur_code().globals[i as usize].clone();
                let namespace = self.frames.last().unwrap().namespace;
                let globals = match namespace {
                    Some(reference) => self.module_globals(reference),
                    None => &self.globals,
                };
                let v = globals
                    .get(&name)
                    .or_else(|| self.builtins.get(&name))
                    .cloned()
                    .ok_or_else(|| VmError {
                        kind: VmErrorKind::NameError { name: name.clone() },
                        span,
                    })?;
                if matches!(v, Value::Unbound) {
                    return Err(VmError {
                        kind: VmErrorKind::NameError { name },
                        span,
                    });
                }
                self.stack.push(v);
            }
            Opcode::StoreGlobal(i) => {
                let name = self.cur_code().globals[i as usize].clone();
                let v = self.pop();
                if let Some(reference) = self.frames.last().unwrap().namespace {
                    self.module_globals_mut(reference).insert(name, v);
                } else {
                    self.globals.insert(name, v);
                }
            }
            Opcode::ImportModule(i) => {
                let name = self.cur_code().globals[i as usize].clone();
                self.import_module(&name, span)?;
            }
            Opcode::ImportName(i) => {
                let name = self.cur_code().globals[i as usize].clone();
                let receiver = self.pop();
                let value = self.import_name(receiver, &name, span)?;
                self.stack.push(value);
            }
            Opcode::PopTop => {
                self.pop();
            }
            Opcode::DupTop => {
                let value = self.stack.last().expect("stack underflow").clone();
                self.stack.push(value);
            }
            Opcode::SwapTop => {
                let length = self.stack.len();
                self.stack.swap(length - 1, length - 2);
            }
            Opcode::MakeClass(name_index, base_count)
            | Opcode::MakeProtocolClass(name_index, base_count, _) => {
                let declared_protocol = if let Opcode::MakeProtocolClass(_, _, runtime_checkable) =
                    instr.opcode
                {
                    let Value::Obj(members) = self.pop() else {
                        unreachable!("MAKE_PROTOCOL_CLASS expects a member table");
                    };
                    let Object::Dict(members) = self.heap.get(members) else {
                        unreachable!("protocol member table");
                    };
                    let members = members
                        .iter()
                        .map(|(name, method)| {
                            let (KeyRep::Str(name), Value::Bool(method)) = (name, method) else {
                                unreachable!("protocol member table entry");
                            };
                            (name.clone(), *method)
                        })
                        .collect();
                    Some(ProtocolMembers {
                        members,
                        runtime_checkable,
                    })
                } else {
                    None
                };
                let namespace = self.pop();
                let Value::Obj(namespace_ref) = namespace else {
                    unreachable!()
                };
                let Object::Dict(entries) = self.heap.get(namespace_ref) else {
                    unreachable!()
                };
                let mut attrs = IndexMap::new();
                for (key, value) in entries {
                    let KeyRep::Str(name) = key else {
                        unreachable!()
                    };
                    attrs.insert(name.clone(), value.clone());
                }
                let mut bases = Vec::new();
                for _ in 0..base_count {
                    let Value::Obj(base) = self.pop() else {
                        unreachable!()
                    };
                    if !matches!(self.heap.get(base), Object::Class { .. }) {
                        return Err(VmError {
                            kind: VmErrorKind::TypeError {
                                message: "class base must be a class".into(),
                            },
                            span,
                        });
                    }
                    bases.push(base);
                }
                bases.reverse();
                let protocol = declared_protocol.map(|declared| {
                    let mut members = IndexMap::new();
                    for base in bases.iter().rev() {
                        if let Object::Class {
                            protocol: Some(info),
                            ..
                        } = self.heap.get(*base)
                        {
                            members.extend(info.members.clone());
                        }
                    }
                    members.extend(declared.members);
                    Box::new(ProtocolMembers {
                        members,
                        runtime_checkable: declared.runtime_checkable,
                    })
                });
                let name = self.cur_code().globals[name_index as usize].clone();
                let class = self.heap.alloc_object(Object::Class {
                    name,
                    bases,
                    attrs,
                    typed_dict: false,
                    named_tuple_fields: None,
                    dataclass_fields: None,
                    dataclass_flags: None,
                    dataclass_schema: Vec::new(),
                    protocol,
                    enum_class: false,
                });
                self.stack.push(Value::Obj(class));
                if self.heap.should_collect() {
                    self.collect_garbage();
                }
            }
            Opcode::MakeTypedDictClass(name_index) => {
                let name = self.cur_code().globals[name_index as usize].clone();
                let class = self.heap.alloc_object(Object::Class {
                    name,
                    bases: Vec::new(),
                    attrs: IndexMap::new(),
                    typed_dict: true,
                    named_tuple_fields: None,
                    dataclass_fields: None,
                    dataclass_flags: None,
                    dataclass_schema: Vec::new(),
                    protocol: None,
                    enum_class: false,
                });
                self.stack.push(Value::Obj(class));
                if self.heap.should_collect() {
                    self.collect_garbage();
                }
            }
            Opcode::MakeNamedTupleClass(name_index) => {
                let Value::Obj(defaults_ref) = self.pop() else {
                    unreachable!()
                };
                let Object::Dict(defaults) = self.heap.get(defaults_ref) else {
                    unreachable!()
                };
                let attrs = defaults
                    .iter()
                    .map(|(key, value)| {
                        let KeyRep::Str(name) = key else {
                            unreachable!()
                        };
                        (name.clone(), value.clone())
                    })
                    .collect();
                let Value::Obj(fields_ref) = self.pop() else {
                    unreachable!()
                };
                let Object::Tuple(fields) = self.heap.get(fields_ref) else {
                    unreachable!()
                };
                let fields: Vec<String> = fields
                    .iter()
                    .map(|field| {
                        let Value::Obj(reference) = field else {
                            unreachable!()
                        };
                        let Object::String(name) = self.heap.get(*reference) else {
                            unreachable!()
                        };
                        name.clone()
                    })
                    .collect();
                let name = self.cur_code().globals[name_index as usize].clone();
                let class = self.heap.alloc_object(Object::Class {
                    name,
                    bases: Vec::new(),
                    attrs,
                    typed_dict: false,
                    named_tuple_fields: Some(fields),
                    dataclass_fields: None,
                    dataclass_flags: None,
                    dataclass_schema: Vec::new(),
                    protocol: None,
                    enum_class: false,
                });
                self.stack.push(Value::Obj(class));
                if self.heap.should_collect() {
                    self.collect_garbage();
                }
            }
            Opcode::MakeDataclassClass(name, bases, flags) => {
                self.make_dataclass(name, bases, flags, span)?;
            }
            Opcode::MakeEnumClass(name_index) => {
                let Value::Obj(namespace_ref) = self.pop() else {
                    unreachable!()
                };
                let Object::Dict(entries) = self.heap.get(namespace_ref) else {
                    unreachable!()
                };
                let members: Vec<(String, Value)> = entries
                    .iter()
                    .map(|(key, value)| {
                        let KeyRep::Str(name) = key else {
                            unreachable!()
                        };
                        (name.clone(), value.clone())
                    })
                    .collect();
                let name = self.cur_code().globals[name_index as usize].clone();
                let class = self.heap.alloc_object(Object::Class {
                    name,
                    bases: Vec::new(),
                    attrs: IndexMap::new(),
                    typed_dict: false,
                    named_tuple_fields: None,
                    dataclass_fields: None,
                    dataclass_flags: None,
                    dataclass_schema: Vec::new(),
                    protocol: None,
                    enum_class: true,
                });
                let mut canonical: Vec<(Value, GcRef)> = Vec::new();
                for (name, value) in members {
                    let reference = if let Some((_, reference)) = canonical
                        .iter()
                        .find(|(other, _)| values_equal(other, &value, &self.heap))
                    {
                        *reference
                    } else {
                        let reference = self.heap.alloc_object(Object::EnumMember {
                            class,
                            name: name.clone(),
                            value: value.clone(),
                        });
                        canonical.push((value, reference));
                        reference
                    };
                    let Object::Class { attrs, .. } = self.heap.get_mut(class) else {
                        unreachable!()
                    };
                    attrs.insert(name, Value::Obj(reference));
                }
                self.stack.push(Value::Obj(class));
                if self.heap.should_collect() {
                    self.collect_garbage();
                }
            }
            Opcode::LoadAttr(index) => {
                let receiver = self.pop();
                let name = self.cur_code().globals[index as usize].clone();
                let value = self.load_attr(receiver, &name, span)?;
                self.stack.push(value);
            }
            Opcode::StoreAttr(index) | Opcode::InitializeAttr(index) => {
                let receiver = self.pop();
                let value = self.pop();
                let name = self.cur_code().globals[index as usize].clone();
                let Value::Obj(reference) = receiver else {
                    unreachable!()
                };
                if let Object::Instance { class, .. } = self.heap.get(reference) {
                    if matches!(
                        self.heap.get(*class),
                        Object::Class {
                            named_tuple_fields: Some(_),
                            ..
                        }
                    ) {
                        return Err(VmError {
                            kind: VmErrorKind::AttributeError {
                                message: "can't set attribute".into(),
                            },
                            span,
                        });
                    }
                }
                if let Object::Instance { class, .. } = self.heap.get(reference) {
                    if let Object::Class {
                        dataclass_fields: Some(fields),
                        dataclass_flags: Some(flags),
                        ..
                    } = self.heap.get(*class)
                    {
                        if flags.frozen && matches!(instr.opcode, Opcode::StoreAttr(_)) {
                            return Err(frozen_write_error(&name, span));
                        }
                        if flags.slots && !fields.contains(&name) {
                            return Err(VmError {
                                kind: VmErrorKind::AttributeError {
                                    message: format!("cannot assign to field '{name}'"),
                                },
                                span,
                            });
                        }
                    }
                }
                match self.heap.get_mut(reference) {
                    Object::Instance { attrs, .. } | Object::Class { attrs, .. } => {
                        attrs.insert(name, value);
                    }
                    _ => {
                        return Err(VmError {
                            kind: VmErrorKind::AttributeError {
                                message: format!("object has no attribute '{name}'"),
                            },
                            span,
                        })
                    }
                }
            }
            Opcode::BinaryAdd
            | Opcode::BinarySub
            | Opcode::BinaryMul
            | Opcode::BinaryDiv
            | Opcode::BinaryMod
            | Opcode::BinaryBitOr
            | Opcode::BinaryBitAnd
            | Opcode::BinaryBitXor
            | Opcode::InPlaceAdd
            | Opcode::InPlaceSetSub
            | Opcode::InPlaceSetOr
            | Opcode::InPlaceSetAnd
            | Opcode::InPlaceSetXor => {
                let right = self.pop();
                let left = self.pop();
                let result = binary_op(&left, &right, instr.opcode, &mut self.heap)
                    .map_err(|kind| VmError { kind, span })?;
                self.stack.push(result);
                // String `+` allocates; collect if the threshold was crossed.
                if self.heap.should_collect() {
                    self.collect_garbage();
                }
            }
            Opcode::BeginClassNamespace => {
                let namespace = self.heap.alloc_object(Object::Dict(IndexMap::new()));
                self.frames
                    .last_mut()
                    .unwrap()
                    .class_namespaces
                    .push(namespace);
                if self.heap.should_collect() {
                    self.collect_garbage();
                }
            }
            Opcode::LoadClassName(index) => {
                let name = self.cur_code().globals[index as usize].clone();
                let namespace = *self.frames.last().unwrap().class_namespaces.last().unwrap();
                let Object::Dict(entries) = self.heap.get(namespace) else {
                    unreachable!()
                };
                let value = entries
                    .get(&KeyRep::Str(name.clone()))
                    .cloned()
                    .ok_or(VmError {
                        kind: VmErrorKind::NameError { name },
                        span,
                    })?;
                self.stack.push(value);
            }
            Opcode::StoreClassName(index) => {
                let value = self.pop();
                let name = self.cur_code().globals[index as usize].clone();
                let namespace = *self.frames.last().unwrap().class_namespaces.last().unwrap();
                let Object::Dict(entries) = self.heap.get_mut(namespace) else {
                    unreachable!()
                };
                entries.insert(KeyRep::Str(name), value);
            }
            Opcode::EndClassNamespace => {
                let namespace = self
                    .frames
                    .last_mut()
                    .unwrap()
                    .class_namespaces
                    .pop()
                    .unwrap();
                self.stack.push(Value::Obj(namespace));
            }
            Opcode::Raise | Opcode::RaiseCause => {
                let explicit_cause = matches!(instr.opcode, Opcode::RaiseCause);
                let cause = if explicit_cause {
                    match self.pop() {
                        Value::None_ => None,
                        Value::Obj(reference) => {
                            let Object::Exception {
                                class,
                                message,
                                cause,
                                suppress_context,
                                span: cause_span,
                            } = self.heap.get(reference)
                            else {
                                return Err(VmError {
                                    kind: VmErrorKind::TypeError {
                                        message: "exception causes must derive from BaseException"
                                            .into(),
                                    },
                                    span,
                                });
                            };
                            Some(Box::new(VmError {
                                kind: VmErrorKind::Raised {
                                    class,
                                    message: message.clone(),
                                    cause: cause.clone(),
                                    suppress_context: *suppress_context,
                                },
                                span: *cause_span,
                            }))
                        }
                        _ => {
                            return Err(VmError {
                                kind: VmErrorKind::TypeError {
                                    message: "exception causes must derive from BaseException"
                                        .into(),
                                },
                                span,
                            });
                        }
                    }
                } else {
                    None
                };
                let value = self.pop();
                let Value::Obj(reference) = value else {
                    return Err(VmError {
                        kind: VmErrorKind::TypeError {
                            message: "exceptions must derive from BaseException".into(),
                        },
                        span,
                    });
                };
                let Object::Exception {
                    class,
                    message,
                    cause: existing_cause,
                    suppress_context,
                    ..
                } = self.heap.get(reference)
                else {
                    return Err(VmError {
                        kind: VmErrorKind::TypeError {
                            message: "exceptions must derive from BaseException".into(),
                        },
                        span,
                    });
                };
                return Err(VmError {
                    kind: VmErrorKind::Raised {
                        class,
                        message: message.clone(),
                        cause: if explicit_cause {
                            cause
                        } else {
                            existing_cause.clone()
                        },
                        suppress_context: explicit_cause || *suppress_context,
                    },
                    span,
                });
            }
            Opcode::AssertFail => {
                let message = self.pop();
                let message = if matches!(message, Value::None_) {
                    String::new()
                } else {
                    format_value(&message, &self.heap)
                };
                return Err(VmError {
                    kind: VmErrorKind::Raised {
                        class: "AssertionError",
                        message,
                        cause: None,
                        suppress_context: false,
                    },
                    span,
                });
            }
            Opcode::SetupExcept(target) => {
                let stack_len = self.stack.len();
                let start = self.frames.last().unwrap().ip;
                self.frames
                    .last_mut()
                    .unwrap()
                    .handlers
                    .push(ExceptionHandler {
                        start,
                        target: target as usize,
                        stack_len,
                        is_finally: false,
                    });
            }
            Opcode::PopExcept => {
                self.frames
                    .last_mut()
                    .unwrap()
                    .handlers
                    .pop()
                    .expect("missing exception handler");
            }
            Opcode::SetupFinally(target) => {
                let stack_len = self.stack.len();
                let start = self.frames.last().unwrap().ip;
                self.frames
                    .last_mut()
                    .unwrap()
                    .handlers
                    .push(ExceptionHandler {
                        start,
                        target: target as usize,
                        stack_len,
                        is_finally: true,
                    });
            }
            Opcode::SetupWith(target) => {
                let entered = self.pop();
                let manager = self.pop();
                let stack_len = self.stack.len();
                self.stack.push(entered);
                let frame = self.frames.last_mut().unwrap();
                let start = frame.ip;
                frame.contexts.push(manager);
                frame.handlers.push(ExceptionHandler {
                    start,
                    target: target as usize,
                    stack_len,
                    is_finally: true,
                });
            }
            Opcode::LoadWithExit => {
                let manager = self
                    .frames
                    .last_mut()
                    .unwrap()
                    .contexts
                    .pop()
                    .expect("missing with manager");
                let exit = self.load_attr(manager, "__exit__", span)?;
                self.stack.push(exit);
            }
            Opcode::LoadPendingErrorType => {
                let value = self
                    .frames
                    .last()
                    .unwrap()
                    .pending_error
                    .as_ref()
                    .map(|error| Value::Builtin(Builtin::Exception(error.error.class())))
                    .unwrap_or(Value::None_);
                self.stack.push(value);
            }
            Opcode::LoadPendingErrorValue => {
                let error = self
                    .frames
                    .last()
                    .unwrap()
                    .pending_error
                    .as_ref()
                    .map(|error| &error.error);
                let value = if let Some(error) = error {
                    let (cause, suppress_context) = error.cause();
                    Value::Obj(self.heap.alloc_object(Object::Exception {
                        class: error.class(),
                        message: error.message(),
                        cause,
                        suppress_context,
                        span: error.span,
                    }))
                } else {
                    Value::None_
                };
                self.stack.push(value);
            }
            Opcode::FinishWith => {
                let result = self.pop();
                if self.value_truthy(&result) {
                    self.frames.last_mut().unwrap().pending_error = None;
                }
            }
            Opcode::PopFinally => {
                let handler = self
                    .frames
                    .last_mut()
                    .unwrap()
                    .handlers
                    .pop()
                    .expect("missing finally handler");
                debug_assert!(handler.is_finally);
            }
            Opcode::EndFinally => {
                let frame = self.frames.last_mut().unwrap();
                if let Some(error) = frame.pending_error.take() {
                    return Err(self.propagate_error(error));
                }
                if let Some(value) = frame.pending_return.take() {
                    self.complete_return(value);
                } else if let Some(target) = self.frames.last_mut().unwrap().pending_jump.take() {
                    self.transfer_jump(target);
                }
            }
            Opcode::TransferJump(target) => self.transfer_jump(target as usize),
            Opcode::ExceptionMatches(index) => {
                let name = self.cur_code().globals[index as usize].clone();
                let error = self
                    .frames
                    .last()
                    .unwrap()
                    .active_exceptions
                    .last()
                    .expect("missing active exception");
                let error = &error.error;
                self.stack.push(Value::Bool(
                    name == "Exception"
                        || name == error.class()
                        || (name == "AttributeError" && error.class() == "FrozenInstanceError"),
                ));
            }
            Opcode::LoadCurrentException => {
                let error = self
                    .frames
                    .last()
                    .unwrap()
                    .active_exceptions
                    .last()
                    .expect("missing active exception");
                let error = &error.error;
                let (cause, suppress_context) = error.cause();
                let value = self.heap.alloc_object(Object::Exception {
                    class: error.class(),
                    message: error.message(),
                    cause,
                    suppress_context,
                    span: error.span,
                });
                self.stack.push(Value::Obj(value));
            }
            Opcode::ClearException => {
                self.frames.last_mut().unwrap().active_exceptions.pop();
            }
            Opcode::Reraise => {
                let error = self
                    .frames
                    .last_mut()
                    .unwrap()
                    .active_exceptions
                    .pop()
                    .expect("missing active exception");
                return Err(self.propagate_error(error));
            }
            Opcode::PushUnbound => self.stack.push(Value::Unbound),
            Opcode::UnaryNeg => {
                let v = self.pop();
                let result = unary_neg(&v).map_err(|kind| VmError { kind, span })?;
                self.stack.push(result);
            }
            Opcode::UnaryNot => {
                let v = self.pop();
                let truthy = self.value_truthy(&v);
                self.stack.push(Value::Bool(!truthy));
            }
            Opcode::Compare(op) => {
                let right = self.pop();
                let left = self.pop();
                let result = compare(&left, &right, op, &self.heap, span)
                    .map_err(|kind| VmError { kind, span })?;
                self.stack.push(Value::Bool(result));
            }
            Opcode::CompareKeepRight(op) => {
                let right = self.pop();
                let left = self.pop();
                let result = compare(&left, &right, op, &self.heap, span)
                    .map_err(|kind| VmError { kind, span })?;
                self.stack.push(right);
                self.stack.push(Value::Bool(result));
            }
            Opcode::Jump(target) => self.jump(target)?,
            // Conditional jumps inspect the top of stack without popping it
            // (M2): the compiler balances every condition with an explicit
            // POP_TOP on each path, which is what makes operand-yielding
            // `and`/`or` and conditional expressions possible.
            Opcode::JumpIfFalse(target) => {
                let v = self.stack.last().expect("stack underflow");
                if !self.value_truthy(v) {
                    self.jump(target)?;
                }
            }
            Opcode::JumpIfLocalBound(slot, target) => {
                if !matches!(
                    self.frames.last().unwrap().locals[slot as usize],
                    Value::Unbound
                ) {
                    self.jump(target)?;
                }
            }
            Opcode::JumpIfTrue(target) => {
                let v = self.stack.last().expect("stack underflow");
                if self.value_truthy(v) {
                    self.jump(target)?;
                }
            }
            Opcode::CallFunction(n) => {
                let args = self.pop_args(n);
                let callee = self.pop();
                self.call(callee, args, span)?;
            }
            Opcode::CallChecked(index) => {
                let site = self.cur_code().calls[index as usize].clone();
                let values = self.pop_args(site.args.len() as u8);
                let callee = self.pop();
                let mut args = Vec::new();
                for (kind, value) in site.args.into_iter().zip(values) {
                    match kind {
                        CallArgKind::Positional => args.push((None, value)),
                        CallArgKind::Keyword(name) => args.push((Some(name), value)),
                        CallArgKind::Starred => {
                            let Value::Obj(reference) = value else {
                                return Err(VmError {
                                    kind: VmErrorKind::TypeError {
                                        message: "argument after * must be an iterable".into(),
                                    },
                                    span,
                                });
                            };
                            let (Object::Tuple(items) | Object::List(items)) =
                                self.heap.get(reference)
                            else {
                                return Err(VmError {
                                    kind: VmErrorKind::TypeError {
                                        message: "argument after * must be an iterable".into(),
                                    },
                                    span,
                                });
                            };
                            args.extend(items.iter().cloned().map(|item| (None, item)));
                        }
                        CallArgKind::KwStarred => {
                            let Value::Obj(reference) = value else {
                                return Err(VmError {
                                    kind: VmErrorKind::TypeError {
                                        message: "argument after ** must be a mapping".into(),
                                    },
                                    span,
                                });
                            };
                            let Object::Dict(entries) = self.heap.get(reference) else {
                                return Err(VmError {
                                    kind: VmErrorKind::TypeError {
                                        message: "argument after ** must be a mapping".into(),
                                    },
                                    span,
                                });
                            };
                            for (key, item) in entries {
                                let KeyRep::Str(name) = key else {
                                    return Err(VmError {
                                        kind: VmErrorKind::TypeError {
                                            message: "keywords must be strings".into(),
                                        },
                                        span,
                                    });
                                };
                                args.push((Some(name.clone()), item.clone()));
                            }
                        }
                    }
                }
                self.call_checked(callee, args, span)?;
            }
            Opcode::MakeCheckedClosure(index, count) => {
                let code = self.cur_code().nested[index as usize].clone();
                let mut values = self.pop_args(count).into_iter();
                let defaults = code
                    .signature
                    .as_ref()
                    .expect("checked signature")
                    .iter()
                    .map(|param| {
                        if param.has_default {
                            Some(values.next().expect("default operand"))
                        } else {
                            None
                        }
                    })
                    .collect();
                let frame_index = self.frames.len() - 1;
                let parent_upvalues = self.frames.last().unwrap().upvalues.clone();
                let upvalues = code
                    .upvalues
                    .iter()
                    .map(|uv| match uv.kind {
                        UpvalueKind::Local(slot) => {
                            self.find_or_create_open_upvalue(frame_index, slot)
                        }
                        UpvalueKind::Upvalue(index) => parent_upvalues[index as usize],
                    })
                    .collect();
                let reference = self.heap.alloc_object(Object::Closure {
                    code,
                    upvalues,
                    defaults,
                    namespace: self.frames.last().unwrap().namespace,
                });
                self.stack.push(Value::Obj(reference));
                if self.heap.should_collect() {
                    self.collect_garbage();
                }
            }
            Opcode::MakeClosure(i) => {
                // Resolve against the *currently executing* code object, so
                // `nested` travels with the scope that defines it (REPL-safe).
                let code = self.cur_code().nested[i as usize].clone();
                if code.upvalues.is_empty() {
                    // No captured cells: a plain function, no heap object.
                    self.stack.push(Value::Function(code));
                } else {
                    let frame_index = self.frames.len() - 1;
                    let parent_upvalues = self.frames.last().unwrap().upvalues.clone();
                    let mut upvalues = Vec::with_capacity(code.upvalues.len());
                    for uv in &code.upvalues {
                        let cell = match uv.kind {
                            UpvalueKind::Local(slot) => {
                                self.find_or_create_open_upvalue(frame_index, slot)
                            }
                            UpvalueKind::Upvalue(k) => parent_upvalues[k as usize],
                        };
                        upvalues.push(cell);
                    }
                    let r = self.heap.alloc_object(Object::Closure {
                        code,
                        upvalues,
                        defaults: Vec::new(),
                        namespace: None,
                    });
                    self.stack.push(Value::Obj(r));
                    if self.heap.should_collect() {
                        self.collect_garbage();
                    }
                }
            }
            Opcode::GetUpvalue(i) => {
                let r = self.frames.last().unwrap().upvalues[i as usize];
                let v = self.read_upvalue(r);
                if matches!(v, Value::Unbound) {
                    return Err(VmError {
                        kind: VmErrorKind::NameError {
                            name: self.cur_code().upvalues[i as usize].name.clone(),
                        },
                        span,
                    });
                }
                self.stack.push(v);
            }
            Opcode::StoreUpvalue(i) => {
                let v = self.pop();
                let r = self.frames.last().unwrap().upvalues[i as usize];
                self.write_upvalue(r, v);
            }
            Opcode::MakeList(n) => {
                let elements = self.pop_args(n);
                let r = self.heap.alloc_object(Object::List(elements));
                self.stack.push(Value::Obj(r));
                if self.heap.should_collect() {
                    self.collect_garbage();
                }
            }
            Opcode::MakeSet(n) => {
                let values = self.pop_args(n);
                let mut entries = IndexSet::with_capacity(n as usize);
                for value in &values {
                    entries.insert(to_keyrep(value, &self.heap, span)?);
                }
                let reference = self.heap.alloc_object(Object::Set(entries));
                self.stack.push(Value::Obj(reference));
                if self.heap.should_collect() {
                    self.collect_garbage();
                }
            }
            Opcode::MakeDict(n) => {
                // 2n values: key, value, key, value, ... (top = last value).
                let mut pairs = Vec::with_capacity(n as usize);
                for _ in 0..n {
                    let value = self.pop();
                    let key = self.pop();
                    pairs.push((key, value));
                }
                let mut entries = IndexMap::with_capacity(n as usize);
                for (key, value) in pairs.into_iter().rev() {
                    let keyrep = to_keyrep(&key, &self.heap, span)?;
                    entries.insert(keyrep, value);
                }
                let r = self.heap.alloc_object(Object::Dict(entries));
                self.stack.push(Value::Obj(r));
                if self.heap.should_collect() {
                    self.collect_garbage();
                }
            }
            Opcode::MakeTuple(n) => {
                let elements = self.pop_args(n);
                let r = self.heap.alloc_object(Object::Tuple(elements));
                self.stack.push(Value::Obj(r));
                if self.heap.should_collect() {
                    self.collect_garbage();
                }
            }
            Opcode::UnpackSequence(n) => {
                let value = self.pop();
                let elements = unpack_sequence(&value, n, &self.heap, span)?;
                // Push right-to-left so the first item ends on top (CPython
                // UNPACK_SEQUENCE): in-order stores then pop in source order.
                for el in elements.into_iter().rev() {
                    self.stack.push(el);
                }
            }
            Opcode::UnpackEx(before, after) => {
                let source = self.pop();
                let values =
                    finite_sequence(&source, &self.heap).map_err(|kind| VmError { kind, span })?;
                let before = before as usize;
                let after = after as usize;
                if values.len() < before + after {
                    return Err(VmError {
                        kind: VmErrorKind::ValueError {
                            message: "not enough values to unpack".into(),
                        },
                        span,
                    });
                }
                let rest = self
                    .heap
                    .alloc_object(Object::List(values[before..values.len() - after].to_vec()));
                let mut unpacked = values[..before].to_vec();
                unpacked.push(Value::Obj(rest));
                unpacked.extend_from_slice(&values[values.len() - after..]);
                self.stack.extend(unpacked.into_iter().rev());
                if self.heap.should_collect() {
                    self.collect_garbage();
                }
            }
            Opcode::LoadSubscript => {
                let index = self.pop();
                let obj = self.pop();
                let v = subscript_get(&obj, &index, &mut self.heap, span)?;
                self.stack.push(v);
                if self.heap.should_collect() {
                    self.collect_garbage();
                }
            }
            Opcode::LoadSubscriptKeep => {
                let index = self.pop();
                let obj = self.pop();
                let value = subscript_get(&obj, &index, &mut self.heap, span)?;
                self.stack.push(obj);
                self.stack.push(index);
                self.stack.push(value);
                if self.heap.should_collect() {
                    self.collect_garbage();
                }
            }
            Opcode::ListAppend | Opcode::ListExtend => {
                let value = self.pop();
                let receiver = self.pop();
                let Value::Obj(reference) = receiver else {
                    return Err(VmError {
                        kind: VmErrorKind::TypeError {
                            message: "list receiver required".into(),
                        },
                        span,
                    });
                };
                let replacement = if instr.opcode == Opcode::ListAppend {
                    vec![value]
                } else {
                    finite_iterable(&value, &mut self.heap)
                        .map_err(|kind| VmError { kind, span })?
                };
                let Object::List(items) = self.heap.get_mut(reference) else {
                    return Err(VmError {
                        kind: VmErrorKind::TypeError {
                            message: "list receiver required".into(),
                        },
                        span,
                    });
                };
                items.extend(replacement);
                self.stack.push(Value::None_);
                if self.heap.should_collect() {
                    self.collect_garbage();
                }
            }
            Opcode::SetAdd => {
                let value = self.pop();
                let receiver = self.pop();
                let key = to_keyrep(&value, &self.heap, span)?;
                let Value::Obj(reference) = receiver else {
                    unreachable!("SET_ADD receiver is compiler-owned")
                };
                let Object::Set(entries) = self.heap.get_mut(reference) else {
                    unreachable!("SET_ADD receiver is compiler-owned")
                };
                entries.insert(key);
                self.stack.push(Value::None_);
            }
            Opcode::CallSetMethod(method) => {
                let argument = method.takes_argument().then(|| self.pop());
                let receiver = self.pop();
                let result = self.call_set_method(receiver, method, argument, span)?;
                self.stack.push(result);
                if self.heap.should_collect() {
                    self.collect_garbage();
                }
            }
            Opcode::CallDictMethod(method, count) => {
                let args = self.pop_args(count);
                let receiver = self.pop();
                let result = self.call_dict_method(receiver, method, args, span)?;
                self.stack.push(result);
                if self.heap.should_collect() {
                    self.collect_garbage();
                }
            }
            Opcode::LoadSlice | Opcode::StoreSlice => {
                let step = self.pop();
                let stop = self.pop();
                let start = self.pop();
                let source = self.pop();
                if instr.opcode == Opcode::LoadSlice {
                    let value = slice_read(&source, &start, &stop, &step, &mut self.heap)
                        .map_err(|kind| VmError { kind, span })?;
                    self.stack.push(value);
                } else {
                    let replacement = self.pop();
                    slice_write(&source, &start, &stop, &step, &replacement, &mut self.heap)
                        .map_err(|kind| VmError { kind, span })?;
                }
                if self.heap.should_collect() {
                    self.collect_garbage();
                }
            }
            Opcode::StoreSubscript => {
                let value = self.pop();
                let index = self.pop();
                let obj = self.pop();
                subscript_set(&obj, &index, value, &mut self.heap, span)?;
            }
            Opcode::StoreSubscriptValueFirst => {
                let index = self.pop();
                let obj = self.pop();
                let value = self.pop();
                subscript_set(&obj, &index, value, &mut self.heap, span)?;
            }
            Opcode::GetIter => {
                let source = self.pop();
                let dict_len = match &source {
                    Value::Obj(reference) => match self.heap.get(*reference) {
                        Object::List(_) | Object::Tuple(_) | Object::String(_) => None,
                        Object::Instance { class, .. }
                            if matches!(
                                self.heap.get(*class),
                                Object::Class {
                                    named_tuple_fields: Some(_),
                                    ..
                                }
                            ) =>
                        {
                            None
                        }
                        Object::Dict(entries) => Some(entries.len()),
                        Object::Set(entries) => Some(entries.len()),
                        _ => {
                            return Err(VmError {
                                kind: VmErrorKind::TypeError {
                                    message: "object is not iterable".into(),
                                },
                                span,
                            })
                        }
                    },
                    _ => {
                        return Err(VmError {
                            kind: VmErrorKind::TypeError {
                                message: "object is not iterable".into(),
                            },
                            span,
                        })
                    }
                };
                let iterator = self.heap.alloc_object(Object::Iterator {
                    source,
                    cursor: 0,
                    dict_len,
                });
                self.stack.push(Value::Obj(iterator));
                if self.heap.should_collect() {
                    self.collect_garbage();
                }
            }
            Opcode::ForIter(target) => {
                let Value::Obj(iterator) = self
                    .stack
                    .last()
                    .cloned()
                    .expect("FOR_ITER without iterator")
                else {
                    unreachable!("FOR_ITER requires an iterator object")
                };
                let (source, cursor, dict_len) = match self.heap.get(iterator) {
                    Object::Iterator {
                        source,
                        cursor,
                        dict_len,
                    } => (source.clone(), *cursor, *dict_len),
                    _ => unreachable!("FOR_ITER requires an iterator object"),
                };
                let next = match source {
                    Value::Obj(reference) => match self.heap.get(reference) {
                        Object::List(items) | Object::Tuple(items) => items.get(cursor).cloned(),
                        Object::Instance { class, attrs }
                            if matches!(
                                self.heap.get(*class),
                                Object::Class {
                                    named_tuple_fields: Some(_),
                                    ..
                                }
                            ) =>
                        {
                            attrs.get_index(cursor).map(|(_, value)| value.clone())
                        }
                        Object::String(value) => value
                            .chars()
                            .nth(cursor)
                            .map(|c| Value::Obj(self.heap.alloc_string(c.to_string()))),
                        Object::Dict(entries) => {
                            if Some(entries.len()) != dict_len {
                                return Err(VmError {
                                    kind: VmErrorKind::RuntimeError {
                                        message: "dictionary changed size during iteration".into(),
                                    },
                                    span,
                                });
                            }
                            let key = entries.get_index(cursor).map(|(key, _)| key.clone());
                            key.map(|key| keyrep_to_value(&key, &mut self.heap))
                        }
                        Object::Set(entries) => {
                            if Some(entries.len()) != dict_len {
                                return Err(VmError {
                                    kind: VmErrorKind::RuntimeError {
                                        message: "set changed size during iteration".into(),
                                    },
                                    span,
                                });
                            }
                            let key = entries.get_index(cursor).cloned();
                            key.map(|key| keyrep_to_value(&key, &mut self.heap))
                        }
                        _ => unreachable!("iterator source was checked by GET_ITER"),
                    },
                    _ => unreachable!("iterator source was checked by GET_ITER"),
                };
                if let Some(value) = next {
                    if let Object::Iterator { cursor, .. } = self.heap.get_mut(iterator) {
                        *cursor += 1;
                    }
                    self.stack.push(value);
                    if self.heap.should_collect() {
                        self.collect_garbage();
                    }
                } else {
                    self.pop();
                    self.jump(target)?;
                }
            }
            Opcode::ReturnValue => {
                let v = self.pop();
                self.complete_return(v);
            }
        }
        Ok(())
    }

    fn jump(&mut self, target: i32) -> Result<(), VmError> {
        let frame = self.frames.last_mut().unwrap();
        frame.ip = target as usize;
        // A jump to `len` is the virtual end of the stream; `run_loop` treats
        // it as frame completion.
        debug_assert!(
            frame.ip <= frame.code.instructions.len(),
            "jump out of range"
        );
        Ok(())
    }

    /// Find an open upvalue cell for `(frame_index, slot)` or create one.
    /// Closures created in the same frame from the same cell share it, so
    /// mutations through either are visible to both (Python semantics).
    fn find_or_create_open_upvalue(&mut self, frame_index: usize, slot: u8) -> GcRef {
        for &r in &self.open_upvalues {
            let open = match self.heap.get(r) {
                Object::Upvalue { open: Some(o), .. } => *o,
                _ => continue,
            };
            if open == (frame_index, slot as u16) {
                return r;
            }
        }
        let r = self.heap.alloc_object(Object::Upvalue {
            open: Some((frame_index, slot as u16)),
            closed: Value::None_,
        });
        self.open_upvalues.push(r);
        r
    }

    /// Read an upvalue's current value: the referenced frame's slot while it
    /// is open, otherwise the closed copy.
    fn read_upvalue(&self, r: GcRef) -> Value {
        match self.heap.get(r) {
            Object::Upvalue {
                open: Some((fi, slot)),
                ..
            } => self.frames[*fi].locals[*slot as usize].clone(),
            Object::Upvalue { open: None, closed } => closed.clone(),
            _ => unreachable!("upvalue cells are Object::Upvalue"),
        }
    }

    /// Write through an upvalue: into the referenced frame's slot while open,
    /// otherwise into the closed copy.
    fn write_upvalue(&mut self, r: GcRef, v: Value) {
        match self.heap.get_mut(r) {
            Object::Upvalue {
                open: Some((fi, slot)),
                ..
            } => self.frames[*fi].locals[*slot as usize] = v,
            Object::Upvalue { open: None, closed } => *closed = v,
            _ => unreachable!("upvalue cells are Object::Upvalue"),
        }
    }

    /// Close every open upvalue whose frame is `frame_index`, copying the
    /// slot value into the cell before the frame is discarded.
    fn close_upvalues_for_frame(&mut self, frame_index: usize) {
        let mut i = 0;
        while i < self.open_upvalues.len() {
            let r = self.open_upvalues[i];
            let is_mine = matches!(
                self.heap.get(r),
                Object::Upvalue {
                    open: Some((fi, _)),
                    ..
                } if *fi == frame_index
            );
            if is_mine {
                let value = match self.heap.get(r) {
                    Object::Upvalue {
                        open: Some((_, slot)),
                        ..
                    } => self.frames[frame_index].locals[*slot as usize].clone(),
                    _ => Value::None_,
                };
                if let Object::Upvalue { open, closed } = self.heap.get_mut(r) {
                    *open = None;
                    *closed = value;
                }
                self.open_upvalues.swap_remove(i);
            } else {
                i += 1;
            }
        }
    }

    fn call(&mut self, callee: Value, args: Vec<Value>, span: Span) -> Result<(), VmError> {
        if matches!(&callee, Value::Obj(reference) if matches!(self.heap.get(*reference), Object::Class { .. } | Object::BoundMethod { .. }))
        {
            return self.call_checked(
                callee,
                args.into_iter().map(|value| (None, value)).collect(),
                span,
            );
        }
        if matches!(&callee, Value::Obj(reference) if matches!(self.heap.get(*reference), Object::Closure { code, .. } if code.signature.is_some()))
        {
            return self.call_checked(
                callee,
                args.into_iter().map(|value| (None, value)).collect(),
                span,
            );
        }
        match callee {
            Value::Function(code) => {
                self.push_frame(code, Vec::new(), args, span, None)?;
            }
            Value::Obj(r) => {
                let (code, upvalues, namespace) = match self.heap.get(r) {
                    Object::Closure {
                        code,
                        upvalues,
                        namespace,
                        ..
                    } => (code.clone(), upvalues.clone(), *namespace),
                    _ => {
                        return Err(VmError {
                            kind: VmErrorKind::TypeError {
                                message: "object is not callable".into(),
                            },
                            span,
                        })
                    }
                };
                self.push_frame(code, upvalues, args, span, namespace)?;
            }
            Value::Builtin(b) => {
                let result = self.call_builtin(b, args, span)?;
                // Allocation-capable builtins (including repr and attribute
                // probes) must also collect when no other allocating opcode
                // occurs in a loop. Root their result before this safe point.
                self.stack.push(result);
                if self.heap.should_collect() {
                    self.collect_garbage();
                }
            }
            Value::Unbound
            | Value::Ellipsis
            | Value::Int(_)
            | Value::BigInt(_)
            | Value::Float(_)
            | Value::Bool(_)
            | Value::None_ => {
                return Err(VmError {
                    kind: VmErrorKind::TypeError {
                        message: "object is not callable".into(),
                    },
                    span,
                });
            }
        }
        Ok(())
    }

    fn call_checked(
        &mut self,
        callee: Value,
        args: Vec<(Option<String>, Value)>,
        span: Span,
    ) -> Result<(), VmError> {
        if let Value::Obj(reference) = &callee {
            match self.heap.get(*reference) {
                Object::BoundMethod { receiver, callable } => {
                    let receiver = *receiver;
                    let callable = callable.clone();
                    let mut bound_args = vec![(None, Value::Obj(receiver))];
                    bound_args.extend(args);
                    return self.call_checked(callable, bound_args, span);
                }
                Object::Class { .. } => {
                    let class = *reference;
                    if matches!(
                        self.heap.get(class),
                        Object::Class {
                            protocol: Some(_),
                            ..
                        }
                    ) {
                        return Err(VmError {
                            kind: VmErrorKind::TypeError {
                                message: "Protocols cannot be instantiated".into(),
                            },
                            span,
                        });
                    }
                    if let Object::Class {
                        named_tuple_fields: Some(fields),
                        attrs,
                        ..
                    } = self.heap.get(class)
                    {
                        let fields = fields.clone();
                        let defaults = attrs.clone();
                        let mut supplied: Vec<Option<Value>> = vec![None; fields.len()];
                        let mut positional = 0usize;
                        for (name, value) in args {
                            let index = if let Some(name) = name {
                                fields
                                    .iter()
                                    .position(|field| field == &name)
                                    .ok_or_else(|| VmError {
                                        kind: VmErrorKind::TypeError {
                                            message: format!(
                                                "unexpected keyword argument '{name}'"
                                            ),
                                        },
                                        span,
                                    })?
                            } else {
                                let index = positional;
                                positional += 1;
                                if index >= fields.len() {
                                    return Err(VmError {
                                        kind: VmErrorKind::TypeError {
                                            message: "too many positional arguments".into(),
                                        },
                                        span,
                                    });
                                }
                                index
                            };
                            if supplied[index].is_some() {
                                return Err(VmError {
                                    kind: VmErrorKind::TypeError {
                                        message: format!(
                                            "multiple values for argument '{}'",
                                            fields[index]
                                        ),
                                    },
                                    span,
                                });
                            }
                            supplied[index] = Some(value);
                        }
                        let mut values = IndexMap::new();
                        for (field, value) in fields.iter().zip(supplied) {
                            let value = value.or_else(|| defaults.get(field).cloned()).ok_or_else(
                                || VmError {
                                    kind: VmErrorKind::TypeError {
                                        message: format!("missing required argument '{field}'"),
                                    },
                                    span,
                                },
                            )?;
                            values.insert(field.clone(), value);
                        }
                        let instance = self.heap.alloc_object(Object::Instance {
                            class,
                            attrs: values,
                        });
                        self.stack.push(Value::Obj(instance));
                        return Ok(());
                    }
                    if matches!(
                        self.heap.get(class),
                        Object::Class {
                            typed_dict: true,
                            ..
                        }
                    ) {
                        let mut entries = IndexMap::new();
                        for (name, value) in args {
                            let Some(name) = name else {
                                return Err(VmError {
                                    kind: VmErrorKind::TypeError {
                                        message: "TypedDict constructor requires keyword arguments"
                                            .into(),
                                    },
                                    span,
                                });
                            };
                            if entries.insert(KeyRep::Str(name.clone()), value).is_some() {
                                return Err(VmError {
                                    kind: VmErrorKind::TypeError {
                                        message: format!(
                                            "multiple values for keyword argument '{name}'"
                                        ),
                                    },
                                    span,
                                });
                            }
                        }
                        let value = self.heap.alloc_object(Object::Dict(entries));
                        self.stack.push(Value::Obj(value));
                        return Ok(());
                    }
                    let instance = Value::Obj(self.heap.alloc_object(Object::Instance {
                        class,
                        attrs: IndexMap::new(),
                    }));
                    if let Some(init) = self.class_attr(class, "__init__") {
                        let mut init_args = vec![(None, instance.clone())];
                        init_args.extend(args);
                        self.call_checked(init, init_args, span)?;
                        if let Some(frame) = self.frames.last_mut() {
                            frame.pending_instance = Some(instance);
                        }
                    } else if args.is_empty() {
                        self.stack.push(instance);
                    } else {
                        return Err(VmError {
                            kind: VmErrorKind::TypeError {
                                message: "class takes no arguments".into(),
                            },
                            span,
                        });
                    }
                    return Ok(());
                }
                _ => {}
            }
        }
        if let Value::Obj(reference) = &callee {
            if let Object::Closure {
                code,
                upvalues,
                defaults,
                namespace,
            } = self.heap.get(*reference)
            {
                if let Some(signature) = &code.signature {
                    let code = code.clone();
                    let signature = signature.clone();
                    let upvalues = upvalues.clone();
                    let defaults = defaults.clone();
                    let namespace = *namespace;
                    let bound = bind_arguments(&signature, &defaults, args, &mut self.heap)
                        .map_err(|kind| VmError { kind, span })?;
                    return self.push_frame(code, upvalues, bound, span, namespace);
                }
            }
        }
        if args.iter().any(|(name, _)| name.is_some()) {
            return Err(VmError {
                kind: VmErrorKind::TypeError {
                    message: "this callable does not accept keyword arguments".into(),
                },
                span,
            });
        }
        self.call(
            callee,
            args.into_iter().map(|(_, value)| value).collect(),
            span,
        )
    }

    fn class_attr(&self, class: GcRef, name: &str) -> Option<Value> {
        class_attribute(&self.heap, class, name).map(|(_, value)| value.clone())
    }

    fn load_attr(&mut self, receiver: Value, name: &str, span: Span) -> Result<Value, VmError> {
        let Value::Obj(reference) = receiver else {
            return Err(VmError {
                kind: VmErrorKind::AttributeError {
                    message: format!("object has no attribute '{name}'"),
                },
                span,
            });
        };
        if let Object::EnumMember {
            name: member,
            value,
            ..
        } = self.heap.get(reference)
        {
            return match name {
                "name" => Ok(Value::Obj(self.heap.alloc_string(member.clone()))),
                "value" => Ok(value.clone()),
                _ => Err(VmError {
                    kind: VmErrorKind::AttributeError {
                        message: format!("object has no attribute '{name}'"),
                    },
                    span,
                }),
            };
        }
        if name == "__class__" {
            if let Object::Instance { class, .. } = self.heap.get(reference) {
                return Ok(Value::Obj(*class));
            }
        }
        let value = match self.heap.get(reference) {
            Object::Instance { class, attrs } => {
                if let Some(value) = attrs.get(name) {
                    return Ok(value.clone());
                }
                self.class_attr(*class, name)
            }
            Object::Class { .. } => self.class_attr(reference, name),
            Object::Module { globals, .. } => globals.get(name).cloned(),
            _ => None,
        }
        .ok_or_else(|| VmError {
            kind: VmErrorKind::AttributeError {
                message: format!("object has no attribute '{name}'"),
            },
            span,
        })?;
        if matches!(self.heap.get(reference), Object::Instance { .. })
            && (matches!(&value, Value::Obj(method) if matches!(self.heap.get(*method), Object::Closure { .. }))
                || matches!(value, Value::Builtin(Builtin::Dataclass(_))))
        {
            return Ok(Value::Obj(self.heap.alloc_object(Object::BoundMethod {
                receiver: reference,
                callable: value,
            })));
        }
        Ok(value)
    }

    /// Push a frame for a call, checking arity and the recursion limit.
    fn push_frame(
        &mut self,
        code: Rc<CodeObject>,
        upvalues: Vec<GcRef>,
        args: Vec<Value>,
        span: Span,
        namespace: Option<GcRef>,
    ) -> Result<(), VmError> {
        if args.len() != code.param_count {
            return Err(VmError {
                kind: VmErrorKind::TypeError {
                    message: format!(
                        "{}() takes {} argument(s), got {}",
                        code.name,
                        code.param_count,
                        args.len()
                    ),
                },
                span,
            });
        }
        if self.frames.len() >= MAX_RECURSION_DEPTH {
            return Err(VmError {
                kind: VmErrorKind::RecursionError,
                span,
            });
        }
        let mut locals = Vec::with_capacity(code.local_count);
        locals.extend(args);
        while locals.len() < code.local_count {
            locals.push(if code.signature.is_some() {
                Value::Unbound
            } else {
                Value::None_
            });
        }
        self.frames.push(Frame {
            code,
            ip: 0,
            stack_base: self.stack.len(),
            locals,
            upvalues,
            is_module: false,
            namespace,
            importing: None,
            pending_instance: None,
            class_namespaces: Vec::new(),
            handlers: Vec::new(),
            active_exceptions: Vec::new(),
            pending_return: None,
            pending_jump: None,
            pending_error: None,
            contexts: Vec::new(),
        });
        Ok(())
    }

    fn call_dict_method(
        &mut self,
        receiver: Value,
        method: DictMethod,
        args: Vec<Value>,
        span: Span,
    ) -> Result<Value, VmError> {
        let Value::Obj(reference) = receiver else {
            unreachable!("checked dictionary receiver")
        };
        let Object::Dict(entries) = self.heap.get(reference) else {
            unreachable!("checked dictionary receiver")
        };
        match method {
            DictMethod::Keys => {
                let keys: Vec<_> = entries.keys().cloned().collect();
                let values = keys
                    .iter()
                    .map(|key| keyrep_to_value(key, &mut self.heap))
                    .collect();
                Ok(Value::Obj(self.heap.alloc_object(Object::List(values))))
            }
            DictMethod::Values => {
                let values = entries.values().cloned().collect();
                Ok(Value::Obj(self.heap.alloc_object(Object::List(values))))
            }
            DictMethod::Copy => {
                let entries = entries.clone();
                Ok(Value::Obj(self.heap.alloc_object(Object::Dict(entries))))
            }
            DictMethod::Clear => {
                let Object::Dict(entries) = self.heap.get_mut(reference) else {
                    unreachable!()
                };
                entries.clear();
                Ok(Value::None_)
            }
            DictMethod::Get | DictMethod::Pop | DictMethod::SetDefault => {
                let key = to_keyrep(&args[0], &self.heap, span)?;
                let existing = entries.get(&key).cloned();
                if let Some(value) = existing {
                    if method == DictMethod::Pop {
                        let Object::Dict(entries) = self.heap.get_mut(reference) else {
                            unreachable!()
                        };
                        entries.shift_remove(&key);
                    }
                    return Ok(value);
                }
                if method == DictMethod::Pop && args.len() == 1 {
                    return Err(VmError {
                        kind: VmErrorKind::KeyError {
                            message: debug_keyrep(&key),
                        },
                        span,
                    });
                }
                let default = args.get(1).cloned().unwrap_or(Value::None_);
                if method == DictMethod::SetDefault {
                    let Object::Dict(entries) = self.heap.get_mut(reference) else {
                        unreachable!()
                    };
                    entries.insert(key, default.clone());
                }
                Ok(default)
            }
        }
    }

    fn call_set_method(
        &mut self,
        receiver: Value,
        method: SetMethod,
        argument: Option<Value>,
        span: Span,
    ) -> Result<Value, VmError> {
        let Value::Obj(reference) = receiver else {
            return Err(VmError {
                kind: VmErrorKind::TypeError {
                    message: "set receiver required".into(),
                },
                span,
            });
        };
        let Object::Set(before) = self.heap.get(reference) else {
            return Err(VmError {
                kind: VmErrorKind::TypeError {
                    message: "set receiver required".into(),
                },
                span,
            });
        };
        let before = before.clone();
        match method {
            SetMethod::Add | SetMethod::Discard | SetMethod::Remove => {
                let key = to_keyrep(
                    argument.as_ref().expect("checked method argument"),
                    &self.heap,
                    span,
                )?;
                let Object::Set(entries) = self.heap.get_mut(reference) else {
                    unreachable!()
                };
                match method {
                    SetMethod::Add => {
                        entries.insert(key);
                    }
                    SetMethod::Discard => {
                        entries.shift_remove(&key);
                    }
                    SetMethod::Remove => {
                        if !entries.shift_remove(&key) {
                            return Err(VmError {
                                kind: VmErrorKind::KeyError {
                                    message: format_keyrep(&key),
                                },
                                span,
                            });
                        }
                    }
                    _ => unreachable!(),
                }
                Ok(Value::None_)
            }
            SetMethod::Pop => {
                let Object::Set(entries) = self.heap.get_mut(reference) else {
                    unreachable!()
                };
                let key = entries.pop().ok_or_else(|| VmError {
                    kind: VmErrorKind::KeyError {
                        message: "pop from an empty set".into(),
                    },
                    span,
                })?;
                Ok(keyrep_to_value(&key, &mut self.heap))
            }
            SetMethod::Clear => {
                let Object::Set(entries) = self.heap.get_mut(reference) else {
                    unreachable!()
                };
                entries.clear();
                Ok(Value::None_)
            }
            SetMethod::Copy => Ok(Value::Obj(self.heap.alloc_object(Object::Set(before)))),
            _ => {
                let other = set_keys(
                    argument.as_ref().expect("checked method argument"),
                    &self.heap,
                    span,
                )?;
                match method {
                    SetMethod::IsSubset => Ok(Value::Bool(before.is_subset(&other))),
                    SetMethod::IsSuperset => Ok(Value::Bool(before.is_superset(&other))),
                    SetMethod::IsDisjoint => Ok(Value::Bool(before.is_disjoint(&other))),
                    _ => {
                        let result = set_result(&before, &other, method);
                        if matches!(
                            method,
                            SetMethod::Update
                                | SetMethod::IntersectionUpdate
                                | SetMethod::DifferenceUpdate
                                | SetMethod::SymmetricDifferenceUpdate
                        ) {
                            *self.heap.get_mut(reference) = Object::Set(result);
                            Ok(Value::None_)
                        } else {
                            Ok(Value::Obj(self.heap.alloc_object(Object::Set(result))))
                        }
                    }
                }
            }
        }
    }

    fn is_instance(&self, value: &Value, target: &Value, span: Span) -> Result<bool, VmError> {
        match target {
            Value::Builtin(Builtin::RuntimeType("int")) => {
                return Ok(matches!(
                    value,
                    Value::Int(_) | Value::BigInt(_) | Value::Bool(_)
                ));
            }
            Value::Builtin(Builtin::RuntimeType("float")) => {
                return Ok(matches!(value, Value::Float(_)))
            }
            Value::Builtin(Builtin::RuntimeType("bool")) => {
                return Ok(matches!(value, Value::Bool(_)))
            }
            Value::Builtin(Builtin::RuntimeType("str")) => {
                return Ok(
                    matches!(value, Value::Obj(reference) if matches!(self.heap.get(*reference), Object::String(_))),
                );
            }
            Value::Obj(target) => match self.heap.get(*target) {
                Object::Tuple(items) => {
                    for item in items {
                        if self.is_instance(value, item, span)? {
                            return Ok(true);
                        }
                    }
                    return Ok(false);
                }
                Object::Class {
                    protocol: Some(protocol),
                    ..
                } => {
                    if !protocol.runtime_checkable {
                        return Err(VmError {
                            kind: VmErrorKind::TypeError {
                                message: "Instance checks require a runtime-checkable protocol"
                                    .into(),
                            },
                            span,
                        });
                    }
                    return Ok(protocol.members.iter().all(|(name, method)| {
                        self.protocol_member(value, name)
                            .is_some_and(|value| !method || !matches!(value, Value::None_))
                    }));
                }
                Object::Class { .. } => {
                    let mut pending = match value {
                        Value::Obj(reference) => match self.heap.get(*reference) {
                            Object::Instance { class, .. } | Object::EnumMember { class, .. } => {
                                vec![*class]
                            }
                            _ => Vec::new(),
                        },
                        _ => Vec::new(),
                    };
                    let mut seen = std::collections::HashSet::new();
                    while let Some(class) = pending.pop() {
                        if class == *target {
                            return Ok(true);
                        }
                        if seen.insert(class) {
                            if let Object::Class { bases, .. } = self.heap.get(class) {
                                pending.extend(bases);
                            }
                        }
                    }
                    return Ok(false);
                }
                _ => {}
            },
            _ => {}
        }
        Err(VmError {
            kind: VmErrorKind::TypeError {
                message: "isinstance() arg 2 must be a type or tuple of types".into(),
            },
            span,
        })
    }

    fn protocol_member(&self, value: &Value, name: &str) -> Option<Value> {
        let Value::Obj(reference) = value else {
            return None;
        };
        match self.heap.get(*reference) {
            Object::Instance { class, attrs } => attrs
                .get(name)
                .cloned()
                .or_else(|| self.class_attr(*class, name)),
            Object::Module { globals, .. } => globals.get(name).cloned(),
            Object::Class { .. } => self.class_attr(*reference, name),
            _ => None,
        }
    }

    fn call_builtin(&mut self, b: Builtin, args: Vec<Value>, span: Span) -> Result<Value, VmError> {
        match b {
            Builtin::IsInstance => {
                let (value, target) = two_args(&args, "isinstance", span)?;
                self.is_instance(value, target, span).map(Value::Bool)
            }
            Builtin::RuntimeType(name) => Err(VmError {
                kind: VmErrorKind::TypeError {
                    message: format!("construction of '{name}' is unavailable"),
                },
                span,
            }),
            Builtin::Repr => {
                check_arity("repr", 1, &args, span)?;
                Ok(Value::Obj(
                    self.heap.alloc_string(format_item(&args[0], &self.heap)),
                ))
            }
            Builtin::HasAttr => {
                check_arity("hasattr", 2, &args, span)?;
                let name = match &args[1] {
                    Value::Obj(reference) => match self.heap.get(*reference) {
                        Object::String(name) => name.clone(),
                        _ => {
                            return Err(VmError {
                                kind: VmErrorKind::TypeError {
                                    message: "attribute name must be string".into(),
                                },
                                span,
                            })
                        }
                    },
                    _ => {
                        return Err(VmError {
                            kind: VmErrorKind::TypeError {
                                message: "attribute name must be string".into(),
                            },
                            span,
                        })
                    }
                };
                if name == "__dict__" {
                    if let Value::Obj(reference) = &args[0] {
                        if let Object::Instance { class, .. } = self.heap.get(*reference) {
                            return Ok(Value::Bool(class_has_instance_dict(&self.heap, *class)));
                        }
                    }
                }
                match self.load_attr(args[0].clone(), &name, span) {
                    Ok(_) => Ok(Value::Bool(true)),
                    Err(error) if error.class() == "AttributeError" => Ok(Value::Bool(false)),
                    Err(error) => Err(error),
                }
            }
            Builtin::Dataclass(method) => {
                let count = match method {
                    DataclassMethod::Repr | DataclassMethod::Hash => 1,
                    DataclassMethod::FrozenSetAttr => 3,
                    _ => 2,
                };
                check_arity("dataclass method", count, &args, span)?;
                match method {
                    DataclassMethod::Repr => Ok(Value::Obj(
                        self.heap.alloc_string(format_value(&args[0], &self.heap)),
                    )),
                    DataclassMethod::Hash => Ok(Value::Int(
                        hash_value(&args[0], &self.heap).map_err(|kind| VmError { kind, span })?,
                    )),
                    DataclassMethod::FrozenSetAttr => {
                        let name = format_value(&args[1], &self.heap);
                        Err(frozen_write_error(&name, span))
                    }
                    DataclassMethod::Eq => {
                        Ok(Value::Bool(values_equal(&args[0], &args[1], &self.heap)))
                    }
                    DataclassMethod::Ne => {
                        Ok(Value::Bool(!values_equal(&args[0], &args[1], &self.heap)))
                    }
                    method => {
                        let comparison = ordered(&args[0], &args[1], &self.heap)
                            .map_err(|kind| VmError { kind, span })?;
                        use std::cmp::Ordering::{Equal, Greater, Less};
                        let result = match method {
                            DataclassMethod::Lt => comparison == Some(Less),
                            DataclassMethod::Le => matches!(comparison, Some(Less | Equal)),
                            DataclassMethod::Gt => comparison == Some(Greater),
                            DataclassMethod::Ge => matches!(comparison, Some(Greater | Equal)),
                            _ => unreachable!(),
                        };
                        Ok(Value::Bool(result))
                    }
                }
            }
            Builtin::Print => {
                let parts: Vec<String> = args.iter().map(|v| format_value(v, &self.heap)).collect();
                let line = parts.join(" ");
                if let Some((_, max_bytes)) = self.limits {
                    if line.len() + 1 > max_bytes.saturating_sub(self.output.len()) {
                        return Err(VmError {
                            kind: VmErrorKind::OutputLimit,
                            span,
                        });
                    }
                }
                self.output.push_str(&line);
                self.output.push('\n');
                Ok(Value::None_)
            }
            Builtin::Exception(class) => {
                if args.len() > 1 {
                    return Err(VmError {
                        kind: VmErrorKind::TypeError {
                            message: format!("{class}() takes at most one argument"),
                        },
                        span,
                    });
                }
                let message = args
                    .first()
                    .map(|value| format_value(value, &self.heap))
                    .unwrap_or_default();
                Ok(Value::Obj(self.heap.alloc_object(Object::Exception {
                    class,
                    message,
                    cause: None,
                    suppress_context: false,
                    span,
                })))
            }
            Builtin::Len => {
                if args.len() != 1 {
                    return Err(VmError {
                        kind: VmErrorKind::TypeError {
                            message: "len() takes exactly one argument".into(),
                        },
                        span,
                    });
                }
                match &args[0] {
                    Value::Obj(r) => match self.heap.get(*r) {
                        Object::String(s) => Ok(Value::Int(s.chars().count() as i64)),
                        Object::List(elements) => Ok(Value::Int(elements.len() as i64)),
                        Object::Tuple(elements) => Ok(Value::Int(elements.len() as i64)),
                        Object::Instance { class, attrs }
                            if matches!(
                                self.heap.get(*class),
                                Object::Class {
                                    named_tuple_fields: Some(_),
                                    ..
                                }
                            ) =>
                        {
                            Ok(Value::Int(attrs.len() as i64))
                        }
                        Object::Dict(entries) => Ok(Value::Int(entries.len() as i64)),
                        Object::Set(entries) => Ok(Value::Int(entries.len() as i64)),
                        _ => Err(VmError {
                            kind: VmErrorKind::TypeError {
                                message: "len() of an unsized object".into(),
                            },
                            span,
                        }),
                    },
                    _ => Err(VmError {
                        kind: VmErrorKind::TypeError {
                            message: "len() of a non-container object".into(),
                        },
                        span,
                    }),
                }
            }
            Builtin::Set => {
                let entries = match args.as_slice() {
                    [] => IndexSet::new(),
                    [source] => set_keys(source, &self.heap, span)?,
                    _ => {
                        return Err(VmError {
                            kind: VmErrorKind::TypeError {
                                message: "set expected at most 1 argument".into(),
                            },
                            span,
                        })
                    }
                };
                Ok(Value::Obj(self.heap.alloc_object(Object::Set(entries))))
            }
            Builtin::Push => {
                let (lst, v) = two_args(&args, "push", span)?;
                let Value::Obj(r) = lst else {
                    return Err(VmError {
                        kind: VmErrorKind::TypeError {
                            message: "push() first argument must be a list".into(),
                        },
                        span,
                    });
                };
                match self.heap.get_mut(*r) {
                    Object::List(elements) => {
                        elements.push(v.clone());
                        Ok(Value::None_)
                    }
                    _ => Err(VmError {
                        kind: VmErrorKind::TypeError {
                            message: "push() first argument must be a list".into(),
                        },
                        span,
                    }),
                }
            }
            Builtin::Pop => {
                if args.len() != 1 {
                    return Err(VmError {
                        kind: VmErrorKind::TypeError {
                            message: "pop() takes exactly one argument".into(),
                        },
                        span,
                    });
                }
                let Value::Obj(r) = &args[0] else {
                    return Err(VmError {
                        kind: VmErrorKind::TypeError {
                            message: "pop() argument must be a list".into(),
                        },
                        span,
                    });
                };
                match self.heap.get_mut(*r) {
                    Object::List(elements) => elements.pop().ok_or_else(|| VmError {
                        kind: VmErrorKind::IndexError {
                            message: "pop from empty list".into(),
                        },
                        span,
                    }),
                    _ => Err(VmError {
                        kind: VmErrorKind::TypeError {
                            message: "pop() argument must be a list".into(),
                        },
                        span,
                    }),
                }
            }
            Builtin::Get => {
                let (d, k) = two_args(&args, "get", span)?;
                let Value::Obj(r) = d else {
                    return Err(VmError {
                        kind: VmErrorKind::TypeError {
                            message: "get() first argument must be a dict".into(),
                        },
                        span,
                    });
                };
                match self.heap.get(*r) {
                    Object::Dict(entries) => {
                        let keyrep = to_keyrep(k, &self.heap, span)?;
                        Ok(entries.get(&keyrep).cloned().unwrap_or(Value::None_))
                    }
                    _ => Err(VmError {
                        kind: VmErrorKind::TypeError {
                            message: "get() first argument must be a dict".into(),
                        },
                        span,
                    }),
                }
            }
            Builtin::Has => {
                let (c, x) = two_args(&args, "has", span)?;
                let result =
                    contains(c, x, &self.heap, span).map_err(|kind| VmError { kind, span })?;
                Ok(Value::Bool(result))
            }
            Builtin::Keys => {
                if args.len() != 1 {
                    return Err(VmError {
                        kind: VmErrorKind::TypeError {
                            message: "keys() takes exactly one argument".into(),
                        },
                        span,
                    });
                }
                let Value::Obj(r) = &args[0] else {
                    return Err(VmError {
                        kind: VmErrorKind::TypeError {
                            message: "keys() argument must be a list, tuple, or dict".into(),
                        },
                        span,
                    });
                };
                match self.heap.get(*r) {
                    // A list or tuple iterates its own elements: `keys`
                    // returns it.
                    Object::List(_) | Object::Tuple(_) => Ok(args[0].clone()),
                    Object::Dict(entries) => {
                        let keyreps: Vec<KeyRep> = entries.keys().cloned().collect();
                        let keys: Vec<Value> = keyreps
                            .iter()
                            .map(|k| keyrep_to_value(k, &mut self.heap))
                            .collect();
                        let r = self.heap.alloc_object(Object::List(keys));
                        Ok(Value::Obj(r))
                    }
                    _ => Err(VmError {
                        kind: VmErrorKind::TypeError {
                            message: "keys() argument must be a list, tuple, or dict".into(),
                        },
                        span,
                    }),
                }
            }
        }
    }
}

impl Default for Vm {
    fn default() -> Self {
        Self::new()
    }
}

/// Format a container element for `print` output. Strings are quoted with
/// single quotes (Python repr style), so `print([1, "a"])` shows `[1, 'a']`.
fn format_item(v: &Value, heap: &Heap) -> String {
    match v {
        Value::Obj(r) => match heap.get(*r) {
            Object::String(s) => format_string_repr(s),
            _ => format_value(v, heap),
        },
        _ => format_value(v, heap),
    }
}

fn format_string_repr(value: &str) -> String {
    let quote = if value.contains('\'') && !value.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut result = String::new();
    result.push(quote);
    for ch in value.chars() {
        match ch {
            '\\' => result.push_str("\\\\"),
            '\n' => result.push_str("\\n"),
            '\r' => result.push_str("\\r"),
            '\t' => result.push_str("\\t"),
            ch if ch == quote => {
                result.push('\\');
                result.push(ch);
            }
            ch if ch.is_control() => {
                let code = ch as u32;
                result.push_str(&if code <= 0xff {
                    format!("\\x{code:02x}")
                } else if code <= 0xffff {
                    format!("\\u{code:04x}")
                } else {
                    format!("\\U{code:08x}")
                });
            }
            ch => result.push(ch),
        }
    }
    result.push(quote);
    result
}

fn check_arity(name: &str, expected: usize, args: &[Value], span: Span) -> Result<(), VmError> {
    if args.len() == expected {
        Ok(())
    } else {
        Err(VmError {
            kind: VmErrorKind::TypeError {
                message: format!("{name}() takes {expected} arguments, got {}", args.len()),
            },
            span,
        })
    }
}

fn frozen_write_error(name: &str, span: Span) -> VmError {
    VmError {
        kind: VmErrorKind::Raised {
            class: "FrozenInstanceError",
            message: format!("cannot assign to field '{name}'"),
            cause: None,
            suppress_context: false,
        },
        span,
    }
}

/// Python's 64-bit numeric and tuple hash contract. String hashes are process
/// implementation details; equal strings retain equal hashes here as well.
fn class_attribute<'a>(heap: &'a Heap, class: GcRef, name: &str) -> Option<(GcRef, &'a Value)> {
    let Object::Class { bases, attrs, .. } = heap.get(class) else {
        return None;
    };
    attrs.get(name).map(|value| (class, value)).or_else(|| {
        bases
            .iter()
            .find_map(|base| class_attribute(heap, *base, name))
    })
}

fn class_has_instance_dict(heap: &Heap, class: GcRef) -> bool {
    match heap.get(class) {
        Object::Class {
            named_tuple_fields: Some(_),
            ..
        } => false,
        Object::Class {
            dataclass_flags: Some(applepie_bytecode::DataclassFlags { slots: true, .. }),
            bases,
            ..
        } => bases
            .iter()
            .any(|base| class_has_instance_dict(heap, *base)),
        _ => true,
    }
}

fn dataclass_method_fields<'a>(
    heap: &'a Heap,
    class: GcRef,
    name: &str,
    method: DataclassMethod,
) -> Option<&'a [String]> {
    let (owner, value) = class_attribute(heap, class, name)?;
    if !matches!(value, Value::Builtin(Builtin::Dataclass(candidate)) if *candidate == method) {
        return None;
    }
    match heap.get(owner) {
        Object::Class {
            dataclass_fields: Some(fields),
            ..
        } => Some(fields),
        _ => None,
    }
}

fn instance_field<'a>(
    heap: &'a Heap,
    class: GcRef,
    attrs: &'a IndexMap<String, Value>,
    field: &str,
) -> Option<&'a Value> {
    attrs
        .get(field)
        .or_else(|| class_attribute(heap, class, field).map(|(_, value)| value))
}

fn hash_value(value: &Value, heap: &Heap) -> Result<i64, VmErrorKind> {
    const MODULUS: i64 = (1i64 << 61) - 1;
    fn tuple_hash(
        values: impl Iterator<Item = Result<i64, VmErrorKind>>,
    ) -> Result<i64, VmErrorKind> {
        let mut accumulator = 2870177450012600261u64;
        let mut length = 0;
        for lane in values {
            accumulator =
                accumulator.wrapping_add((lane? as u64).wrapping_mul(14029467366897019727));
            accumulator = accumulator
                .rotate_left(31)
                .wrapping_mul(11400714785074694791);
            length += 1;
        }
        accumulator = accumulator.wrapping_add(length ^ (2870177450012600261 ^ 3527539));
        Ok(if accumulator == u64::MAX {
            1546275796
        } else {
            accumulator as i64
        })
    }
    if let Some(integer) = as_integer(value) {
        let result = (integer % BigInt::from(MODULUS)).to_i64().unwrap();
        return Ok(if result == -1 { -2 } else { result });
    }
    match value {
        Value::Float(value) => {
            if value.is_infinite() {
                return Ok(if *value > 0.0 { 314159 } else { -314159 });
            }
            if value.is_nan() {
                return Ok(0);
            }
            let bits = value.abs().to_bits();
            let exponent = ((bits >> 52) & 0x7ff) as i32;
            let mantissa = (bits & ((1u64 << 52) - 1)) | if exponent == 0 { 0 } else { 1u64 << 52 };
            let exponent = (if exponent == 0 {
                -1022
            } else {
                exponent - 1023
            }) - 52;
            let rotate = exponent.rem_euclid(61) as u32;
            let reduced = ((mantissa as u128) << rotate) % (MODULUS as u128);
            let result = if value.is_sign_negative() {
                -(reduced as i64)
            } else {
                reduced as i64
            };
            Ok(if result == -1 { -2 } else { result })
        }
        Value::None_ => Ok(0x128dabcd),
        Value::Obj(reference) => match heap.get(*reference) {
            Object::String(string) => {
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                string.hash(&mut hasher);
                let result = hasher.finish() as i64;
                Ok(if result == -1 { -2 } else { result })
            }
            Object::Tuple(values) => tuple_hash(values.iter().map(|value| hash_value(value, heap))),
            Object::Instance { class, attrs } => {
                if let Some(fields) =
                    dataclass_method_fields(heap, *class, "__hash__", DataclassMethod::Hash)
                {
                    return tuple_hash(fields.iter().map(|field| {
                        let value =
                            instance_field(heap, *class, attrs, field).ok_or_else(|| {
                                VmErrorKind::AttributeError {
                                    message: format!("object has no attribute '{field}'"),
                                }
                            })?;
                        hash_value(value, heap)
                    }));
                }
                if matches!(
                    class_attribute(heap, *class, "__hash__"),
                    Some((_, Value::None_))
                ) {
                    return Err(VmErrorKind::TypeError {
                        message: "unhashable type".into(),
                    });
                }
                Ok(reference.0 as i64)
            }
            _ => Err(VmErrorKind::TypeError {
                message: "unhashable type".into(),
            }),
        },
        _ => Err(VmErrorKind::TypeError {
            message: "unhashable type".into(),
        }),
    }
}

fn format_float(value: f64) -> String {
    if value.is_nan() {
        return "nan".into();
    }
    let rendered = format!("{value:?}");
    if let Some((mantissa, exponent)) = rendered.split_once('e') {
        let exponent = exponent.parse::<i32>().unwrap_or(0);
        format!("{mantissa}e{exponent:+03}")
    } else {
        rendered
    }
}

/// Format a value the way `print` shows it (Python-ish). Heap values are
/// resolved through the heap.
fn format_value(v: &Value, heap: &Heap) -> String {
    match v {
        Value::Int(n) => n.to_string(),
        Value::BigInt(n) => n.to_string(),
        Value::Float(x) => format_float(*x),
        Value::Bool(b) => {
            if *b {
                "True".to_string()
            } else {
                "False".to_string()
            }
        }
        Value::None_ => "None".to_string(),
        Value::Obj(r) => match heap.get(*r) {
            Object::String(s) => s.clone(),
            Object::List(elements) => {
                let inner = elements
                    .iter()
                    .map(|v| format_item(v, heap))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("[{inner}]")
            }
            Object::Tuple(elements) => {
                let inner = elements
                    .iter()
                    .map(|v| format_item(v, heap))
                    .collect::<Vec<_>>()
                    .join(", ");
                if elements.len() == 1 {
                    format!("({inner},)")
                } else {
                    format!("({inner})")
                }
            }
            Object::Dict(entries) => {
                let items: Vec<String> = entries
                    .iter()
                    .map(|(k, v)| format!("{}: {}", format_keyrep(k), format_item(v, heap)))
                    .collect();
                format!("{{{}}}", items.join(", "))
            }
            Object::Set(entries) => {
                if entries.is_empty() {
                    "set()".into()
                } else {
                    format!(
                        "{{{}}}",
                        entries
                            .iter()
                            .map(format_keyrep)
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                }
            }
            Object::Closure { code, .. } => format!("<closure {}>", code.name),
            Object::Module { name, .. } => format!("<module '{name}'>"),
            Object::Upvalue { .. } => "<upvalue>".into(),
            Object::Iterator { .. } => "<iterator>".into(),
            Object::Class { name, .. } => format!("<class '{name}'>"),
            Object::Instance { class, attrs } => match heap.get(*class) {
                Object::Class {
                    name,
                    named_tuple_fields: Some(_),
                    ..
                } => {
                    let parts = attrs
                        .iter()
                        .map(|(field, value)| format!("{field}={}", format_item(value, heap)))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("{name}({parts})")
                }
                Object::Class { name, .. } => {
                    let Some(fields) =
                        dataclass_method_fields(heap, *class, "__repr__", DataclassMethod::Repr)
                    else {
                        return format!("<{name} object>");
                    };
                    let parts = fields
                        .iter()
                        .filter_map(|field| {
                            instance_field(heap, *class, attrs, field)
                                .map(|value| format!("{field}={}", format_item(value, heap)))
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("{name}({parts})")
                }
                _ => unreachable!(),
            },
            Object::BoundMethod { .. } => "<bound method>".into(),
            Object::EnumMember { class, name, .. } => match heap.get(*class) {
                Object::Class { name: owner, .. } => format!("{owner}.{name}"),
                _ => unreachable!(),
            },
            Object::Exception { message, .. } => message.clone(),
        },
        Value::Function(c) => format!("<function {}>", c.name),
        Value::Builtin(b) => format!("<built-in {b}>"),
        Value::Unbound => "<unbound>".into(),
        Value::Ellipsis => "Ellipsis".into(),
    }
}

/// Render a dict key for `print` output. Strings are quoted with single quotes
/// (Python repr style for dict keys).
fn format_keyrep(k: &KeyRep) -> String {
    match k {
        KeyRep::Int(n) => n.to_string(),
        KeyRep::BigInt(n) => n.to_string(),
        KeyRep::Float(bits) => format_float(f64::from_bits(*bits)),
        KeyRep::Bool(b) => {
            if *b {
                "True".into()
            } else {
                "False".into()
            }
        }
        KeyRep::Str(s) => format_string_repr(s),
        KeyRep::Tuple(items) => {
            let inner = items
                .iter()
                .map(format_keyrep)
                .collect::<Vec<_>>()
                .join(", ");
            if items.len() == 1 {
                format!("({inner},)")
            } else {
                format!("({inner})")
            }
        }
    }
}

/// Debug-ish rendering for dict keys (error messages).
fn debug_keyrep(k: &KeyRep) -> String {
    match k {
        KeyRep::Int(n) => format!("Int({n})"),
        KeyRep::BigInt(n) => format!("Int({n})"),
        KeyRep::Float(bits) => format!("Float({})", f64::from_bits(*bits)),
        KeyRep::Bool(b) => format!("Bool({b})"),
        KeyRep::Str(s) => format!("Str({s:?})"),
        KeyRep::Tuple(items) => format!(
            "Tuple({})",
            items
                .iter()
                .map(debug_keyrep)
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// Debug-ish rendering for error messages, preserving the M1 spelling, e.g.
/// `Int(1)` / `Str("a")`.
fn debug_value(v: &Value, heap: &Heap) -> String {
    match v {
        Value::Int(n) => format!("Int({n})"),
        Value::BigInt(n) => format!("Int({n})"),
        Value::Float(x) => format!("Float({x})"),
        Value::Bool(b) => format!("Bool({b})"),
        Value::None_ => "None".into(),
        Value::Obj(r) => match heap.get(*r) {
            Object::String(s) => format!("Str({s:?})"),
            Object::List(elements) => {
                let inner = elements
                    .iter()
                    .map(|v| debug_value(v, heap))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("List([{inner}])")
            }
            Object::Tuple(elements) => {
                let inner = elements
                    .iter()
                    .map(|v| debug_value(v, heap))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("Tuple({inner})")
            }
            Object::Dict(entries) => {
                let mut items: Vec<String> = entries
                    .iter()
                    .map(|(k, v)| format!("{}: {}", debug_keyrep(k), debug_value(v, heap)))
                    .collect();
                items.sort();
                format!("Dict({{{}}})", items.join(", "))
            }
            Object::Set(entries) => format!(
                "Set({{{}}})",
                entries
                    .iter()
                    .map(debug_keyrep)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Object::Closure { .. } => "<closure>".into(),
            Object::Module { name, .. } => format!("<module '{name}'>"),
            Object::Upvalue { .. } => "<upvalue>".into(),
            Object::Iterator { .. } => "<iterator>".into(),
            Object::Class { name, .. } => format!("Class({name})"),
            Object::Instance { .. } => "<instance>".into(),
            Object::BoundMethod { .. } => "<bound method>".into(),
            Object::EnumMember { name, .. } => format!("EnumMember({name})"),
            Object::Exception { class, message, .. } => format!("{class}({message:?})"),
        },
        Value::Function(_) => "<function>".into(),
        Value::Builtin(_) => "<built-in>".into(),
        Value::Unbound => "<unbound>".into(),
        Value::Ellipsis => "Ellipsis".into(),
    }
}

fn set_keys(value: &Value, heap: &Heap, span: Span) -> Result<IndexSet<KeyRep>, VmError> {
    let Value::Obj(reference) = value else {
        return Err(VmError {
            kind: VmErrorKind::TypeError {
                message: "object is not iterable".into(),
            },
            span,
        });
    };
    match heap.get(*reference) {
        Object::List(values) | Object::Tuple(values) => values
            .iter()
            .map(|value| to_keyrep(value, heap, span))
            .collect(),
        Object::String(value) => Ok(value
            .chars()
            .map(|character| KeyRep::Str(character.to_string()))
            .collect()),
        Object::Dict(entries) => Ok(entries.keys().cloned().collect()),
        Object::Set(entries) => Ok(entries.clone()),
        _ => Err(VmError {
            kind: VmErrorKind::TypeError {
                message: "object is not iterable".into(),
            },
            span,
        }),
    }
}

fn set_result(
    left: &IndexSet<KeyRep>,
    right: &IndexSet<KeyRep>,
    method: SetMethod,
) -> IndexSet<KeyRep> {
    let mut result = left.clone();
    match method {
        SetMethod::Update | SetMethod::Union => result.extend(right.iter().cloned()),
        SetMethod::IntersectionUpdate | SetMethod::Intersection => {
            result.retain(|key| right.contains(key));
        }
        SetMethod::DifferenceUpdate | SetMethod::Difference => {
            result.retain(|key| !right.contains(key));
        }
        SetMethod::SymmetricDifferenceUpdate | SetMethod::SymmetricDifference => {
            for key in right {
                if !result.shift_remove(key) {
                    result.insert(key.clone());
                }
            }
        }
        _ => unreachable!("set relation or element method cannot produce a set"),
    }
    result
}

fn binary_op(
    left: &Value,
    right: &Value,
    op: Opcode,
    heap: &mut Heap,
) -> Result<Value, VmErrorKind> {
    if op == Opcode::InPlaceAdd {
        if let Value::Obj(reference) = left {
            if matches!(heap.get(*reference), Object::List(_)) {
                let values = finite_iterable(right, heap)?;
                let Object::List(items) = heap.get_mut(*reference) else {
                    unreachable!("list receiver");
                };
                items.extend(values);
                return Ok(left.clone());
            }
        }
    }
    if matches!(
        op,
        Opcode::BinaryBitOr
            | Opcode::BinaryBitAnd
            | Opcode::BinaryBitXor
            | Opcode::InPlaceSetOr
            | Opcode::InPlaceSetAnd
            | Opcode::InPlaceSetXor
    ) {
        if let (Some(a), Some(b)) = (as_integer(left), as_integer(right)) {
            return Ok(integer_value(match op {
                Opcode::BinaryBitOr | Opcode::InPlaceSetOr => a | b,
                Opcode::BinaryBitAnd | Opcode::InPlaceSetAnd => a & b,
                Opcode::BinaryBitXor | Opcode::InPlaceSetXor => a ^ b,
                _ => unreachable!(),
            }));
        }
    }
    if matches!(
        op,
        Opcode::BinarySub
            | Opcode::BinaryBitOr
            | Opcode::BinaryBitAnd
            | Opcode::BinaryBitXor
            | Opcode::InPlaceSetSub
            | Opcode::InPlaceSetOr
            | Opcode::InPlaceSetAnd
            | Opcode::InPlaceSetXor
    ) {
        if let (Value::Obj(left_ref), Value::Obj(right_ref)) = (left, right) {
            if let (Object::Set(left_set), Object::Set(right_set)) =
                (heap.get(*left_ref), heap.get(*right_ref))
            {
                let method = match op {
                    Opcode::BinarySub | Opcode::InPlaceSetSub => SetMethod::Difference,
                    Opcode::BinaryBitOr | Opcode::InPlaceSetOr => SetMethod::Union,
                    Opcode::BinaryBitAnd | Opcode::InPlaceSetAnd => SetMethod::Intersection,
                    Opcode::BinaryBitXor | Opcode::InPlaceSetXor => SetMethod::SymmetricDifference,
                    _ => unreachable!(),
                };
                let result = set_result(left_set, right_set, method);
                if matches!(
                    op,
                    Opcode::InPlaceSetSub
                        | Opcode::InPlaceSetOr
                        | Opcode::InPlaceSetAnd
                        | Opcode::InPlaceSetXor
                ) {
                    *heap.get_mut(*left_ref) = Object::Set(result);
                    return Ok(left.clone());
                }
                return Ok(Value::Obj(heap.alloc_object(Object::Set(result))));
            }
        }
    }
    match op {
        Opcode::BinaryAdd | Opcode::InPlaceAdd => add(left, right, heap),
        Opcode::BinarySub | Opcode::InPlaceSetSub => sub(left, right, heap),
        Opcode::BinaryMul => mul(left, right, heap),
        Opcode::BinaryDiv => div(left, right, heap),
        Opcode::BinaryMod => modulo(left, right, heap),
        Opcode::BinaryBitOr
        | Opcode::BinaryBitAnd
        | Opcode::BinaryBitXor
        | Opcode::InPlaceSetOr
        | Opcode::InPlaceSetAnd
        | Opcode::InPlaceSetXor => Err(VmErrorKind::TypeError {
            message: "set operands required".into(),
        }),
        _ => unreachable!("only binary ops reach binary_op"),
    }
}

fn add(l: &Value, r: &Value, heap: &mut Heap) -> Result<Value, VmErrorKind> {
    if let (Some(a), Some(b)) = (as_integer(l), as_integer(r)) {
        return Ok(integer_value(a + b));
    }
    match (l, r) {
        (Value::Int(a), Value::Float(b)) => Ok(Value::Float(*a as f64 + b)),
        (Value::Float(a), Value::Int(b)) => Ok(Value::Float(a + *b as f64)),
        (Value::BigInt(a), Value::Float(b)) => Ok(Value::Float(bigint_as_float(a)? + b)),
        (Value::Float(a), Value::BigInt(b)) => Ok(Value::Float(a + bigint_as_float(b)?)),
        (Value::Float(a), Value::Float(b)) => Ok(Value::Float(a + b)),
        (Value::Obj(a), Value::Obj(b)) => {
            let out = match (heap.get(*a), heap.get(*b)) {
                (Object::String(x), Object::String(y)) => {
                    let mut s = String::with_capacity(x.len() + y.len());
                    s.push_str(x);
                    s.push_str(y);
                    s
                }
                // List/tuple concatenation (M7): same-type only.
                (Object::List(x), Object::List(y)) => {
                    let mut els = Vec::with_capacity(x.len() + y.len());
                    els.extend_from_slice(x);
                    els.extend_from_slice(y);
                    return Ok(Value::Obj(heap.alloc_object(Object::List(els))));
                }
                (Object::Tuple(x), Object::Tuple(y)) => {
                    let mut els = Vec::with_capacity(x.len() + y.len());
                    els.extend_from_slice(x);
                    els.extend_from_slice(y);
                    return Ok(Value::Obj(heap.alloc_object(Object::Tuple(els))));
                }
                (Object::Instance { class, attrs }, Object::Tuple(y))
                    if matches!(
                        heap.get(*class),
                        Object::Class {
                            named_tuple_fields: Some(_),
                            ..
                        }
                    ) =>
                {
                    let mut values: Vec<Value> = attrs.values().cloned().collect();
                    values.extend_from_slice(y);
                    return Ok(Value::Obj(heap.alloc_object(Object::Tuple(values))));
                }
                (Object::Tuple(x), Object::Instance { class, attrs })
                    if matches!(
                        heap.get(*class),
                        Object::Class {
                            named_tuple_fields: Some(_),
                            ..
                        }
                    ) =>
                {
                    let mut values = x.clone();
                    values.extend(attrs.values().cloned());
                    return Ok(Value::Obj(heap.alloc_object(Object::Tuple(values))));
                }
                _ => {
                    return Err(VmErrorKind::TypeError {
                        message: format!(
                            "unsupported operand type(s) for +: {} and {}",
                            debug_value(l, heap),
                            debug_value(r, heap)
                        ),
                    })
                }
            };
            Ok(Value::Obj(heap.alloc_string(out)))
        }
        _ => Err(VmErrorKind::TypeError {
            message: format!(
                "unsupported operand type(s) for +: {} and {}",
                debug_value(l, heap),
                debug_value(r, heap)
            ),
        }),
    }
}

/// Convert a runtime `Value` to a hashable dict key (M5). Strings are copied
/// out of the heap into the key's owned text. Lists/closures/functions are
/// unhashable.
/// Pop a tuple/list and validate its length for `UNPACK_SEQUENCE` (M6).
/// Non-tuple/list values raise `TypeError`; a length mismatch raises
/// `ValueError` (Python-spelled messages).
fn unpack_sequence(
    v: &Value,
    expected: u8,
    heap: &Heap,
    span: Span,
) -> Result<Vec<Value>, VmError> {
    let len = match v {
        Value::Obj(r) => match heap.get(*r) {
            Object::List(elements) => elements.len(),
            Object::Tuple(elements) => elements.len(),
            Object::Instance { class, attrs }
                if matches!(
                    heap.get(*class),
                    Object::Class {
                        named_tuple_fields: Some(_),
                        ..
                    }
                ) =>
            {
                attrs.len()
            }
            _ => {
                return Err(VmError {
                    kind: VmErrorKind::TypeError {
                        message: format!("cannot unpack non-sequence {}", type_name(v, heap)),
                    },
                    span,
                })
            }
        },
        _ => {
            return Err(VmError {
                kind: VmErrorKind::TypeError {
                    message: format!("cannot unpack non-sequence {}", type_name(v, heap)),
                },
                span,
            })
        }
    };
    if len != expected as usize {
        return Err(VmError {
            kind: VmErrorKind::ValueError {
                message: if len > expected as usize {
                    format!("too many values to unpack (expected {expected})")
                } else {
                    format!("not enough values to unpack (expected {expected}, got {len})")
                },
            },
            span,
        });
    }
    let Value::Obj(r) = v else {
        unreachable!("validated as a container above");
    };
    Ok(match heap.get(*r) {
        Object::List(elements) => elements.clone(),
        Object::Tuple(elements) => elements.clone(),
        Object::Instance { class, attrs }
            if matches!(
                heap.get(*class),
                Object::Class {
                    named_tuple_fields: Some(_),
                    ..
                }
            ) =>
        {
            attrs.values().cloned().collect()
        }
        _ => unreachable!("validated as a container above"),
    })
}

fn to_keyrep(v: &Value, heap: &Heap, span: Span) -> Result<KeyRep, VmError> {
    match v {
        Value::Int(n) => Ok(KeyRep::Int(*n)),
        Value::BigInt(n) => Ok(KeyRep::BigInt(n.clone())),
        Value::Bool(b) => Ok(KeyRep::Bool(*b)),
        Value::Float(x) => Ok(KeyRep::Float(x.to_bits())),
        Value::Obj(r) => match heap.get(*r) {
            Object::String(s) => Ok(KeyRep::Str(s.clone())),
            Object::Tuple(elements) => {
                let mut keys = Vec::with_capacity(elements.len());
                for el in elements {
                    keys.push(to_keyrep(el, heap, span)?);
                }
                Ok(KeyRep::Tuple(keys))
            }
            _ => Err(VmError {
                kind: VmErrorKind::TypeError {
                    message: "unhashable type".into(),
                },
                span,
            }),
        },
        _ => Err(VmError {
            kind: VmErrorKind::TypeError {
                message: "unhashable type".into(),
            },
            span,
        }),
    }
}

/// Shared index resolution for lists and tuples (M5/M6): `Int` index,
/// negative counts from the end, out of range → `IndexError`.
fn index_sequence(
    elements: &[Value],
    index: &Value,
    span: Span,
    kind: &str,
) -> Result<Value, VmError> {
    Ok(elements[normalized_index(index, elements.len(), span, kind)?].clone())
}

fn normalized_index(
    index: &Value,
    length: usize,
    span: Span,
    kind: &str,
) -> Result<usize, VmError> {
    let integer = match index {
        Value::Bool(value) => Some(BigInt::from(u8::from(*value))),
        _ => as_integer(index),
    };
    let Some(integer) = integer else {
        return Err(VmError {
            kind: VmErrorKind::TypeError {
                message: format!("{kind} indices must be integers"),
            },
            span,
        });
    };
    let len = length as i128;
    let mut idx = integer.to_i128().unwrap_or(if integer < BigInt::zero() {
        i128::MIN
    } else {
        i128::MAX
    });
    if idx < 0 {
        idx += len;
    }
    if idx < 0 || idx >= len {
        return Err(VmError {
            kind: VmErrorKind::IndexError {
                message: format!("{kind} index out of range"),
            },
            span,
        });
    }
    Ok(idx as usize)
}

/// `obj[index]` read (M5/M6). Lists: `Int` index, negative counts from the end,
/// out of range → `IndexError`. Dicts: keyed lookup, missing key → `KeyError`.
/// Tuples (M6): same index rules as lists; stores raise `TypeError`.
fn subscript_get(
    obj: &Value,
    index: &Value,
    heap: &mut Heap,
    span: Span,
) -> Result<Value, VmError> {
    let Value::Obj(r) = obj else {
        return Err(VmError {
            kind: VmErrorKind::TypeError {
                message: format!("'{}' object is not subscriptable", type_name(obj, heap)),
            },
            span,
        });
    };
    match heap.get(*r) {
        Object::List(elements) => index_sequence(elements, index, span, "list"),
        Object::Tuple(elements) => index_sequence(elements, index, span, "tuple"),
        Object::Instance { class, attrs }
            if matches!(
                heap.get(*class),
                Object::Class {
                    named_tuple_fields: Some(_),
                    ..
                }
            ) =>
        {
            let values: Vec<Value> = attrs.values().cloned().collect();
            index_sequence(&values, index, span, "tuple")
        }
        Object::Dict(entries) => {
            let keyrep = to_keyrep(index, heap, span)?;
            entries.get(&keyrep).cloned().ok_or_else(|| VmError {
                kind: VmErrorKind::KeyError {
                    message: format!("key {}", debug_keyrep(&keyrep)),
                },
                span,
            })
        }
        Object::String(value) => {
            let chars: Vec<char> = value.chars().collect();
            let position = normalized_index(index, chars.len(), span, "string")?;
            let character = chars[position].to_string();
            Ok(Value::Obj(heap.alloc_string(character)))
        }
        _ => Err(VmError {
            kind: VmErrorKind::TypeError {
                message: format!("'{}' object is not subscriptable", type_name(obj, heap)),
            },
            span,
        }),
    }
}

/// `obj[index] = value` store (M5). Lists: index mutation; out of range →
/// `IndexError`. Dicts: insert or overwrite a key.
fn subscript_set(
    obj: &Value,
    index: &Value,
    value: Value,
    heap: &mut Heap,
    span: Span,
) -> Result<(), VmError> {
    let Value::Obj(r) = obj else {
        return Err(VmError {
            kind: VmErrorKind::TypeError {
                message: format!(
                    "'{}' object does not support item assignment",
                    type_name(obj, heap)
                ),
            },
            span,
        });
    };
    // For dict stores, resolve the key before taking the mutable borrow (the
    // heap must be shared with `to_keyrep`).
    let precomputed_key = match heap.get(*r) {
        Object::Dict(_) => Some(to_keyrep(index, heap, span)?),
        _ => None,
    };
    match heap.get_mut(*r) {
        Object::List(elements) => {
            let idx = normalized_index(index, elements.len(), span, "list assignment")?;
            elements[idx] = value;
            Ok(())
        }
        Object::Dict(entries) => {
            let keyrep = precomputed_key.expect("dict store precomputed its key");
            entries.insert(keyrep, value);
            Ok(())
        }
        _ => Err(VmError {
            kind: VmErrorKind::TypeError {
                message: format!(
                    "'{}' object does not support item assignment",
                    type_name(obj, heap)
                ),
            },
            span,
        }),
    }
}

/// Extract exactly two arguments, or fail with a `TypeError`.
fn two_args<'a>(
    args: &'a [Value],
    name: &str,
    span: Span,
) -> Result<(&'a Value, &'a Value), VmError> {
    match args {
        [a, b] => Ok((a, b)),
        _ => Err(VmError {
            kind: VmErrorKind::TypeError {
                message: format!("{name}() takes exactly two arguments"),
            },
            span,
        }),
    }
}

/// Rebuild a runtime `Value` from a `KeyRep` (for `keys()` output).
fn keyrep_to_value(k: &KeyRep, heap: &mut Heap) -> Value {
    match k {
        KeyRep::Int(n) => Value::Int(*n),
        KeyRep::BigInt(n) => Value::BigInt(n.clone()),
        KeyRep::Float(bits) => Value::Float(f64::from_bits(*bits)),
        KeyRep::Bool(b) => Value::Bool(*b),
        KeyRep::Str(s) => Value::Obj(heap.alloc_string(s.clone())),
        KeyRep::Tuple(items) => {
            let values = items
                .iter()
                .map(|item| keyrep_to_value(item, heap))
                .collect();
            Value::Obj(heap.alloc_object(Object::Tuple(values)))
        }
    }
}

/// A short type name for error messages, e.g. `list`, `dict`, `int`, `str`.
fn type_name(v: &Value, heap: &Heap) -> String {
    match v {
        Value::Int(_) => "int".into(),
        Value::BigInt(_) => "int".into(),
        Value::Float(_) => "float".into(),
        Value::Bool(_) => "bool".into(),
        Value::None_ => "NoneType".into(),
        Value::Obj(r) => match heap.get(*r) {
            Object::String(_) => "str".into(),
            Object::List(_) => "list".into(),
            Object::Tuple(_) => "tuple".into(),
            Object::Dict(_) => "dict".into(),
            Object::Set(_) => "set".into(),
            Object::Closure { .. } => "function".into(),
            Object::Module { .. } => "module".into(),
            Object::Upvalue { .. } => "upvalue".into(),
            Object::Iterator { .. } => "iterator".into(),
            Object::Class { .. } => "type".into(),
            Object::Instance { class, .. } => match heap.get(*class) {
                Object::Class { name, .. } => name.clone(),
                _ => unreachable!(),
            },
            Object::BoundMethod { .. } => "method".into(),
            Object::EnumMember { class, .. } => match heap.get(*class) {
                Object::Class { name, .. } => name.clone(),
                _ => unreachable!(),
            },
            Object::Exception { class, .. } => (*class).into(),
        },
        Value::Function(_) => "function".into(),
        Value::Builtin(_) => "builtin_function".into(),
        Value::Unbound => "unbound".into(),
        Value::Ellipsis => "ellipsis".into(),
    }
}

fn sub(l: &Value, r: &Value, heap: &Heap) -> Result<Value, VmErrorKind> {
    if let (Some(a), Some(b)) = (as_integer(l), as_integer(r)) {
        return Ok(integer_value(a - b));
    }
    match (l, r) {
        (Value::Int(a), Value::Float(b)) => Ok(Value::Float(*a as f64 - b)),
        (Value::Float(a), Value::Int(b)) => Ok(Value::Float(a - *b as f64)),
        (Value::BigInt(a), Value::Float(b)) => Ok(Value::Float(bigint_as_float(a)? - b)),
        (Value::Float(a), Value::BigInt(b)) => Ok(Value::Float(a - bigint_as_float(b)?)),
        (Value::Float(a), Value::Float(b)) => Ok(Value::Float(a - b)),
        _ => Err(VmErrorKind::TypeError {
            message: format!(
                "unsupported operand type(s) for -: {} and {}",
                debug_value(l, heap),
                debug_value(r, heap)
            ),
        }),
    }
}

fn mul(l: &Value, r: &Value, heap: &Heap) -> Result<Value, VmErrorKind> {
    if let (Some(a), Some(b)) = (as_integer(l), as_integer(r)) {
        return Ok(integer_value(a * b));
    }
    match (l, r) {
        (Value::Int(a), Value::Float(b)) => Ok(Value::Float(*a as f64 * b)),
        (Value::Float(a), Value::Int(b)) => Ok(Value::Float(a * *b as f64)),
        (Value::BigInt(a), Value::Float(b)) => Ok(Value::Float(bigint_as_float(a)? * b)),
        (Value::Float(a), Value::BigInt(b)) => Ok(Value::Float(a * bigint_as_float(b)?)),
        (Value::Float(a), Value::Float(b)) => Ok(Value::Float(a * b)),
        _ => Err(VmErrorKind::TypeError {
            message: format!(
                "unsupported operand type(s) for *: {} and {}",
                debug_value(l, heap),
                debug_value(r, heap)
            ),
        }),
    }
}

fn div(l: &Value, r: &Value, heap: &Heap) -> Result<Value, VmErrorKind> {
    let (a, b) = match (l, r) {
        (Value::Int(a), Value::Int(b)) => (*a as f64, *b as f64),
        (Value::BigInt(a), Value::BigInt(b)) => (bigint_as_float(a)?, bigint_as_float(b)?),
        (Value::BigInt(a), Value::Int(b)) => (bigint_as_float(a)?, *b as f64),
        (Value::Int(a), Value::BigInt(b)) => (*a as f64, bigint_as_float(b)?),
        (Value::Int(a), Value::Float(b)) => (*a as f64, *b),
        (Value::Float(a), Value::Int(b)) => (*a, *b as f64),
        (Value::BigInt(a), Value::Float(b)) => (bigint_as_float(a)?, *b),
        (Value::Float(a), Value::BigInt(b)) => (*a, bigint_as_float(b)?),
        (Value::Float(a), Value::Float(b)) => (*a, *b),
        _ => {
            return Err(VmErrorKind::TypeError {
                message: format!(
                    "unsupported operand type(s) for /: {} and {}",
                    debug_value(l, heap),
                    debug_value(r, heap)
                ),
            })
        }
    };
    if b == 0.0 {
        return Err(VmErrorKind::ZeroDivisionError);
    }
    Ok(Value::Float(a / b))
}

fn modulo(l: &Value, r: &Value, heap: &Heap) -> Result<Value, VmErrorKind> {
    let (Some(a), Some(b)) = (as_integer(l), as_integer(r)) else {
        return Err(VmErrorKind::TypeError {
            message: format!(
                "unsupported operand type(s) for %: {} and {}",
                debug_value(l, heap),
                debug_value(r, heap)
            ),
        });
    };
    if b.is_zero() {
        return Err(VmErrorKind::ZeroDivisionError);
    }
    let remainder = a % &b;
    let result = if !remainder.is_zero() && (remainder < BigInt::zero()) != (b < BigInt::zero()) {
        remainder + b
    } else {
        remainder
    };
    Ok(integer_value(result))
}

fn as_integer(value: &Value) -> Option<BigInt> {
    match value {
        Value::Int(n) => Some(BigInt::from(*n)),
        Value::BigInt(n) => Some(n.clone()),
        Value::Bool(n) => Some(BigInt::from(u8::from(*n))),
        _ => None,
    }
}

fn integer_value(value: BigInt) -> Value {
    if let Some(small) = value.to_i64() {
        Value::Int(small)
    } else {
        Value::BigInt(value)
    }
}

fn bigint_as_float(value: &BigInt) -> Result<f64, VmErrorKind> {
    value
        .to_f64()
        .filter(|value| value.is_finite())
        .ok_or_else(|| VmErrorKind::OverflowError {
            message: "int too large to convert to float".into(),
        })
}

/// Compare an integer against the exact value represented by a binary float.
/// Converting the integer to `f64` first would make adjacent integers above
/// 2**53 compare equal even though Python keeps them distinct.
fn compare_integer_float(integer: &BigInt, float: f64) -> Option<std::cmp::Ordering> {
    use std::cmp::Ordering;

    if float.is_nan() {
        return None;
    }
    if float.is_infinite() {
        return Some(if float.is_sign_positive() {
            Ordering::Less
        } else {
            Ordering::Greater
        });
    }
    let bits = float.to_bits();
    let raw_exponent = ((bits >> 52) & 0x7ff) as i32;
    let fraction = bits & ((1_u64 << 52) - 1);
    let (mantissa, exponent) = if raw_exponent == 0 {
        (fraction, -1074)
    } else {
        ((1_u64 << 52) | fraction, raw_exponent - 1023 - 52)
    };
    let mut numerator = BigInt::from(mantissa);
    if float.is_sign_negative() {
        numerator = -numerator;
    }
    if exponent >= 0 {
        Some(integer.cmp(&(numerator << exponent as usize)))
    } else {
        Some((integer << (-exponent) as usize).cmp(&numerator))
    }
}

fn unary_neg(v: &Value) -> Result<Value, VmErrorKind> {
    match v {
        Value::Int(n) => match n.checked_neg() {
            Some(x) => Ok(Value::Int(x)),
            None => Ok(Value::BigInt(-BigInt::from(*n))),
        },
        Value::BigInt(n) => Ok(integer_value(-n)),
        Value::Float(x) => Ok(Value::Float(-x)),
        _ => Err(VmErrorKind::TypeError {
            message: "bad operand type for unary -".into(),
        }),
    }
}

fn compare(
    left: &Value,
    right: &Value,
    op: CmpOp,
    heap: &Heap,
    span: Span,
) -> Result<bool, VmErrorKind> {
    match op {
        CmpOp::Eq => Ok(values_equal(left, right, heap)),
        CmpOp::NotEq => Ok(!values_equal(left, right, heap)),
        CmpOp::Is => Ok(values_identical(left, right)),
        CmpOp::IsNot => Ok(!values_identical(left, right)),
        CmpOp::In => contains(right, left, heap, span),
        CmpOp::NotIn => Ok(!contains(right, left, heap, span)?),
        CmpOp::Lt | CmpOp::LtEq | CmpOp::Gt | CmpOp::GtEq => {
            let ord = ordered(left, right, heap)?;
            match ord {
                None => Ok(false), // NaN compares false against everything
                Some(o) => Ok(match op {
                    CmpOp::Lt => o == std::cmp::Ordering::Less,
                    CmpOp::LtEq => o != std::cmp::Ordering::Greater,
                    CmpOp::Gt => o == std::cmp::Ordering::Greater,
                    CmpOp::GtEq => o != std::cmp::Ordering::Less,
                    _ => unreachable!(),
                }),
            }
        }
    }
}

fn values_identical(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::None_, Value::None_) => true,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Obj(a), Value::Obj(b)) => a == b,
        (Value::Function(a), Value::Function(b)) => Rc::ptr_eq(a, b),
        (Value::Builtin(a), Value::Builtin(b)) => a == b,
        _ => false,
    }
}

/// Membership test shared by the `in`/`not in` operators (M7) and the `has`
/// builtin (M5). `container` is a list/tuple (deep element equality), a dict
/// (key presence), or a string (substring). Anything else → `TypeError`.
fn contains(container: &Value, item: &Value, heap: &Heap, span: Span) -> Result<bool, VmErrorKind> {
    let Value::Obj(r) = container else {
        return Err(VmErrorKind::TypeError {
            message: "unsupported type for membership test".into(),
        });
    };
    match heap.get(*r) {
        Object::List(elements) | Object::Tuple(elements) => {
            Ok(elements.iter().any(|v| values_equal(v, item, heap)))
        }
        Object::Dict(entries) => {
            let keyrep = to_keyrep(item, heap, span).map_err(|e| e.kind)?;
            Ok(entries.contains_key(&keyrep))
        }
        Object::Set(entries) => {
            let keyrep = to_keyrep(item, heap, span).map_err(|e| e.kind)?;
            Ok(entries.contains(&keyrep))
        }
        Object::String(s) => {
            let Value::Obj(xr) = item else {
                return Ok(false);
            };
            match heap.get(*xr) {
                Object::String(sub) => Ok(s.contains(sub.as_str())),
                _ => Ok(false),
            }
        }
        _ => Err(VmErrorKind::TypeError {
            message: "unsupported type for membership test".into(),
        }),
    }
}

fn values_equal(a: &Value, b: &Value, heap: &Heap) -> bool {
    if let (Some(x), Some(y)) = (as_integer(a), as_integer(b)) {
        return x == y;
    }
    if let (Some(integer), Value::Float(float)) = (as_integer(a), b) {
        return compare_integer_float(&integer, *float) == Some(std::cmp::Ordering::Equal);
    }
    if let (Value::Float(float), Some(integer)) = (a, as_integer(b)) {
        return compare_integer_float(&integer, *float) == Some(std::cmp::Ordering::Equal);
    }
    match (a, b) {
        (Value::Float(x), Value::Float(y)) => x == y,
        (Value::Int(x), Value::Float(y)) => {
            compare_integer_float(&BigInt::from(*x), *y) == Some(std::cmp::Ordering::Equal)
        }
        (Value::Float(x), Value::Int(y)) => {
            compare_integer_float(&BigInt::from(*y), *x) == Some(std::cmp::Ordering::Equal)
        }
        (Value::BigInt(x), Value::Float(y)) => {
            compare_integer_float(x, *y) == Some(std::cmp::Ordering::Equal)
        }
        (Value::Float(x), Value::BigInt(y)) => {
            compare_integer_float(y, *x) == Some(std::cmp::Ordering::Equal)
        }
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::None_, Value::None_) => true,
        (Value::Obj(x), Value::Obj(y)) => match (heap.get(*x), heap.get(*y)) {
            (Object::String(a), Object::String(b)) => a == b,
            (Object::List(a), Object::List(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .zip(b.iter())
                        .all(|(va, vb)| values_equal(va, vb, heap))
            }
            (Object::Tuple(a), Object::Tuple(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .zip(b.iter())
                        .all(|(va, vb)| values_equal(va, vb, heap))
            }
            (Object::Dict(a), Object::Dict(b)) => {
                a.len() == b.len()
                    && a.iter().all(|(k, v)| match b.get(k) {
                        Some(vb) => values_equal(v, vb, heap),
                        None => false,
                    })
            }
            (Object::Set(a), Object::Set(b)) => a == b,
            (Object::Instance { class, attrs }, Object::Tuple(items))
                if matches!(
                    heap.get(*class),
                    Object::Class {
                        named_tuple_fields: Some(_),
                        ..
                    }
                ) =>
            {
                attrs.len() == items.len()
                    && attrs
                        .values()
                        .zip(items)
                        .all(|(a, b)| values_equal(a, b, heap))
            }
            (Object::Tuple(items), Object::Instance { class, attrs })
                if matches!(
                    heap.get(*class),
                    Object::Class {
                        named_tuple_fields: Some(_),
                        ..
                    }
                ) =>
            {
                attrs.len() == items.len()
                    && attrs
                        .values()
                        .zip(items)
                        .all(|(a, b)| values_equal(a, b, heap))
            }
            (
                Object::Instance {
                    class: ca,
                    attrs: a,
                },
                Object::Instance {
                    class: cb,
                    attrs: b,
                },
            ) if matches!(
                heap.get(*ca),
                Object::Class {
                    named_tuple_fields: Some(_),
                    ..
                }
            ) && matches!(
                heap.get(*cb),
                Object::Class {
                    named_tuple_fields: Some(_),
                    ..
                }
            ) =>
            {
                a.len() == b.len()
                    && a.values()
                        .zip(b.values())
                        .all(|(a, b)| values_equal(a, b, heap))
            }
            (
                Object::Instance {
                    class: ca,
                    attrs: a,
                },
                Object::Instance {
                    class: cb,
                    attrs: b,
                },
            ) if ca == cb => {
                if let Some(fields) =
                    dataclass_method_fields(heap, *ca, "__eq__", DataclassMethod::Eq)
                {
                    fields.iter().all(|field| {
                        match (
                            instance_field(heap, *ca, a, field),
                            instance_field(heap, *cb, b, field),
                        ) {
                            (Some(a), Some(b)) => values_equal(a, b, heap),
                            _ => false,
                        }
                    })
                } else {
                    x == y
                }
            }
            (Object::Closure { .. }, Object::Closure { .. }) => x == y,
            (Object::Upvalue { .. }, Object::Upvalue { .. }) => x == y,
            (Object::Class { .. }, Object::Class { .. })
            | (Object::Instance { .. }, Object::Instance { .. })
            | (Object::BoundMethod { .. }, Object::BoundMethod { .. })
            | (Object::EnumMember { .. }, Object::EnumMember { .. })
            | (Object::Exception { .. }, Object::Exception { .. }) => x == y,
            _ => false,
        },
        _ => false,
    }
}

fn ordered(a: &Value, b: &Value, heap: &Heap) -> Result<Option<std::cmp::Ordering>, VmErrorKind> {
    if let (Some(x), Some(y)) = (as_integer(a), as_integer(b)) {
        return Ok(Some(x.cmp(&y)));
    }
    let ord = match (a, b) {
        (Value::Float(x), Value::Float(y)) => x.partial_cmp(y),
        (Value::Int(x), Value::Float(y)) => compare_integer_float(&BigInt::from(*x), *y),
        (Value::Float(x), Value::Int(y)) => {
            compare_integer_float(&BigInt::from(*y), *x).map(std::cmp::Ordering::reverse)
        }
        (Value::BigInt(x), Value::Float(y)) => compare_integer_float(x, *y),
        (Value::Float(x), Value::BigInt(y)) => {
            compare_integer_float(y, *x).map(std::cmp::Ordering::reverse)
        }
        (Value::Obj(x), Value::Obj(y)) => match (heap.get(*x), heap.get(*y)) {
            (Object::String(a), Object::String(b)) => Some(a.cmp(b)),
            // Python lexicographic ordering (M7): the first unequal element
            // pair decides; equal prefixes make the shorter one smaller; an
            // incomparable pair (e.g. NaN) yields `None` so every ordering
            // comparison is false.
            (Object::List(a), Object::List(b)) => {
                return ordered_sequence(a, b, heap);
            }
            (Object::Tuple(a), Object::Tuple(b)) => {
                return ordered_sequence(a, b, heap);
            }
            (
                Object::Instance {
                    class: ca,
                    attrs: a,
                },
                Object::Instance {
                    class: cb,
                    attrs: b,
                },
            ) if ca == cb => {
                let Some(fields) =
                    dataclass_method_fields(heap, *ca, "__lt__", DataclassMethod::Lt)
                else {
                    return Err(VmErrorKind::TypeError {
                        message: "instances do not support ordering".into(),
                    });
                };
                for field in fields {
                    let (Some(a), Some(b)) = (
                        instance_field(heap, *ca, a, field),
                        instance_field(heap, *cb, b, field),
                    ) else {
                        return Err(VmErrorKind::AttributeError {
                            message: format!("object has no attribute '{field}'"),
                        });
                    };
                    if values_equal(a, b, heap) {
                        continue;
                    }
                    return ordered(a, b, heap);
                }
                Some(std::cmp::Ordering::Equal)
            }
            _ => {
                return Err(VmErrorKind::TypeError {
                    message: format!(
                        "'<' not supported between instances of {} and {}",
                        debug_value(a, heap),
                        debug_value(b, heap)
                    ),
                })
            }
        },
        _ => {
            return Err(VmErrorKind::TypeError {
                message: format!(
                    "'<' not supported between instances of {} and {}",
                    debug_value(a, heap),
                    debug_value(b, heap)
                ),
            })
        }
    };
    Ok(ord)
}

/// Lexicographic comparison of two sequences (lists or tuples). Returns
/// `Some(Less/Equal/Greater)`; `None` when an element pair is incomparable
/// (NaN), which makes every ordering comparison false.
fn ordered_sequence(
    a: &[Value],
    b: &[Value],
    heap: &Heap,
) -> Result<Option<std::cmp::Ordering>, VmErrorKind> {
    for (va, vb) in a.iter().zip(b.iter()) {
        match ordered(va, vb, heap)? {
            Some(std::cmp::Ordering::Equal) => {}
            other => return Ok(other),
        }
    }
    Ok(Some(a.len().cmp(&b.len())))
}

fn finite_sequence(value: &Value, heap: &Heap) -> Result<Vec<Value>, VmErrorKind> {
    if let Value::Obj(reference) = value {
        if let Object::List(items) | Object::Tuple(items) = heap.get(*reference) {
            return Ok(items.clone());
        }
        if let Object::Instance { class, attrs } = heap.get(*reference) {
            if matches!(
                heap.get(*class),
                Object::Class {
                    named_tuple_fields: Some(_),
                    ..
                }
            ) {
                return Ok(attrs.values().cloned().collect());
            }
        }
    }
    Err(VmErrorKind::TypeError {
        message: "a list or tuple is required".into(),
    })
}

fn finite_iterable(value: &Value, heap: &mut Heap) -> Result<Vec<Value>, VmErrorKind> {
    if let Ok(sequence) = finite_sequence(value, heap) {
        return Ok(sequence);
    }
    if let Value::Obj(reference) = value {
        let keys: Vec<_> = match heap.get(*reference) {
            Object::Dict(entries) => entries.keys().cloned().collect(),
            Object::Set(entries) => entries.iter().cloned().collect(),
            Object::String(value) => value.chars().map(|c| KeyRep::Str(c.to_string())).collect(),
            _ => {
                return Err(VmErrorKind::TypeError {
                    message: "object is not iterable".into(),
                })
            }
        };
        return Ok(keys.iter().map(|key| keyrep_to_value(key, heap)).collect());
    }
    Err(VmErrorKind::TypeError {
        message: "object is not iterable".into(),
    })
}

struct SlicePlan {
    start: usize,
    stop: usize,
    step: i128,
    indices: Vec<usize>,
}

fn slice_plan(
    length: usize,
    start: &Value,
    stop: &Value,
    step: &Value,
) -> Result<SlicePlan, VmErrorKind> {
    let integer = |value: &Value| -> Result<Option<i128>, VmErrorKind> {
        if matches!(value, Value::None_) {
            return Ok(None);
        }
        let number = match value {
            Value::Bool(value) => Some(BigInt::from(u8::from(*value))),
            _ => as_integer(value),
        };
        let Some(number) = number else {
            return Err(VmErrorKind::TypeError {
                message: "slice indices must be integers or None".into(),
            });
        };
        Ok(Some(number.to_i128().unwrap_or(
            if number < BigInt::zero() {
                i128::MIN
            } else {
                i128::MAX
            },
        )))
    };
    let len = length as i128;
    // Preserve the distinction between unit and extended slices even for an
    // empty receiver: [] [::2] = [x] must fail rather than insert x.
    let step = integer(step)?.unwrap_or(1).clamp(-len - 2, len + 2);
    if step == 0 {
        return Err(VmErrorKind::ValueError {
            message: "slice step cannot be zero".into(),
        });
    }
    let normalize = |bound: Option<i128>, default: i128| {
        let Some(value) = bound else {
            return default;
        };
        let value = value.clamp(-len - 1, len);
        let value = if value < 0 { value + len } else { value };
        if step > 0 {
            value.clamp(0, len)
        } else {
            value.clamp(-1, len - 1)
        }
    };
    let start = normalize(integer(start)?, if step > 0 { 0 } else { len - 1 });
    let stop = normalize(integer(stop)?, if step > 0 { len } else { -1 });
    let mut indices = Vec::new();
    let mut cursor = start;
    while if step > 0 {
        cursor < stop
    } else {
        cursor > stop
    } {
        indices.push(cursor as usize);
        cursor += step;
    }
    Ok(SlicePlan {
        start: start.max(0) as usize,
        stop: stop.max(0) as usize,
        step,
        indices,
    })
}

fn slice_read(
    source: &Value,
    start: &Value,
    stop: &Value,
    step: &Value,
    heap: &mut Heap,
) -> Result<Value, VmErrorKind> {
    let Value::Obj(reference) = source else {
        return Err(VmErrorKind::TypeError {
            message: "object is not sliceable".into(),
        });
    };
    let result = match heap.get(*reference) {
        Object::List(items) | Object::Tuple(items) => {
            let plan = slice_plan(items.len(), start, stop, step)?;
            let values = plan
                .indices
                .iter()
                .map(|index| items[*index].clone())
                .collect();
            if matches!(heap.get(*reference), Object::List(_)) {
                Object::List(values)
            } else {
                Object::Tuple(values)
            }
        }
        Object::Instance { class, attrs }
            if matches!(
                heap.get(*class),
                Object::Class {
                    named_tuple_fields: Some(_),
                    ..
                }
            ) =>
        {
            let values: Vec<Value> = attrs.values().cloned().collect();
            let plan = slice_plan(values.len(), start, stop, step)?;
            Object::Tuple(
                plan.indices
                    .iter()
                    .map(|index| values[*index].clone())
                    .collect(),
            )
        }
        Object::String(value) => {
            let chars: Vec<char> = value.chars().collect();
            let plan = slice_plan(chars.len(), start, stop, step)?;
            Object::String(plan.indices.iter().map(|index| chars[*index]).collect())
        }
        _ => {
            return Err(VmErrorKind::TypeError {
                message: "object is not sliceable".into(),
            })
        }
    };
    Ok(Value::Obj(heap.alloc_object(result)))
}

fn slice_write(
    source: &Value,
    start: &Value,
    stop: &Value,
    step: &Value,
    replacement: &Value,
    heap: &mut Heap,
) -> Result<(), VmErrorKind> {
    // Snapshot before obtaining a mutable receiver, including self-assignment.
    let values = finite_iterable(replacement, heap)?;
    let Value::Obj(reference) = source else {
        return Err(VmErrorKind::TypeError {
            message: "slice assignment requires a list".into(),
        });
    };
    let Object::List(items) = heap.get_mut(*reference) else {
        return Err(VmErrorKind::TypeError {
            message: "slice assignment requires a list".into(),
        });
    };
    let plan = slice_plan(items.len(), start, stop, step)?;
    if plan.step == 1 {
        items.splice(plan.start..plan.stop.max(plan.start), values);
    } else {
        if plan.indices.len() != values.len() {
            return Err(VmErrorKind::ValueError {
                message: "attempt to assign sequence of different size to extended slice".into(),
            });
        }
        for (index, value) in plan.indices.into_iter().zip(values) {
            items[index] = value;
        }
    }
    Ok(())
}

/// Bind evaluated arguments without running user code or allocating heap
/// objects. The result is in declaration order, ready for frame local slots.
fn bind_arguments(
    signature: &[ParamSignature],
    defaults: &[Option<Value>],
    args: Vec<(Option<String>, Value)>,
    heap: &mut Heap,
) -> Result<Vec<Value>, VmErrorKind> {
    let error = |message: String| VmErrorKind::TypeError { message };
    let mut bound = vec![None; signature.len()];
    let positional: Vec<usize> = signature
        .iter()
        .enumerate()
        .filter(|(_, param)| {
            matches!(
                param.kind,
                ParamKind::PositionalOnly | ParamKind::PositionalOrKeyword
            )
        })
        .map(|(index, _)| index)
        .collect();
    let var_positional = signature
        .iter()
        .position(|param| param.kind == ParamKind::VarPositional);
    let var_keyword = signature
        .iter()
        .position(|param| param.kind == ParamKind::VarKeyword);
    let mut extra_positional = Vec::new();
    let mut extra_keyword = IndexMap::new();
    let mut next = 0;
    for (name, value) in args {
        let index = if let Some(name) = name {
            let matched = signature.iter().position(|param| {
                param.name == name
                    && matches!(
                        param.kind,
                        ParamKind::PositionalOnly
                            | ParamKind::PositionalOrKeyword
                            | ParamKind::KeywordOnly
                    )
            });
            if let Some(index) = matched {
                if signature[index].kind != ParamKind::PositionalOnly {
                    index
                } else if var_keyword.is_some() {
                    if extra_keyword.insert(name.clone(), value).is_some() {
                        return Err(error(format!(
                            "multiple values for keyword argument '{name}'"
                        )));
                    }
                    continue;
                } else {
                    return Err(error(format!(
                        "positional-only argument passed by keyword: '{name}'"
                    )));
                }
            } else if var_keyword.is_some() {
                if extra_keyword.insert(name.clone(), value).is_some() {
                    return Err(error(format!(
                        "multiple values for keyword argument '{name}'"
                    )));
                }
                continue;
            } else {
                return Err(error(format!("unexpected keyword argument '{name}'")));
            }
        } else {
            if let Some(&index) = positional.get(next) {
                next += 1;
                index
            } else if var_positional.is_some() {
                extra_positional.push(value);
                continue;
            } else {
                return Err(error("too many positional arguments".into()));
            }
        };
        if bound[index].is_some() {
            return Err(error(format!(
                "multiple values for argument '{}'",
                signature[index].name
            )));
        }
        bound[index] = Some(value);
    }
    if let Some(index) = var_positional {
        let reference = heap.alloc_object(Object::Tuple(extra_positional));
        bound[index] = Some(Value::Obj(reference));
    }
    if let Some(index) = var_keyword {
        let entries = extra_keyword
            .into_iter()
            .map(|(name, value)| (KeyRep::Str(name), value))
            .collect();
        let reference = heap.alloc_object(Object::Dict(entries));
        bound[index] = Some(Value::Obj(reference));
    }
    bound
        .into_iter()
        .enumerate()
        .map(|(index, value)| {
            value
                .or_else(|| defaults.get(index).cloned().flatten())
                .ok_or_else(|| {
                    error(format!(
                        "missing required argument '{}'",
                        signature[index].name
                    ))
                })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use applepie_bytecode::CodeObject;

    #[test]
    fn checked_argument_binding_and_errors() {
        let mut heap = Heap::new();
        let signature = vec![
            ParamSignature {
                name: "a".into(),
                kind: ParamKind::PositionalOnly,
                has_default: false,
            },
            ParamSignature {
                name: "b".into(),
                kind: ParamKind::PositionalOrKeyword,
                has_default: true,
            },
            ParamSignature {
                name: "c".into(),
                kind: ParamKind::KeywordOnly,
                has_default: false,
            },
        ];
        let defaults = vec![None, Some(Value::Int(2)), None];
        let args = vec![(None, Value::Int(1)), (Some("c".into()), Value::Int(3))];
        assert_eq!(
            bind_arguments(&signature, &defaults, args, &mut heap).unwrap(),
            vec![Value::Int(1), Value::Int(2), Value::Int(3)]
        );
        for args in [
            vec![],
            vec![(Some("a".into()), Value::Int(1))],
            vec![(Some("unknown".into()), Value::Int(1))],
            vec![
                (None, Value::Int(1)),
                (None, Value::Int(2)),
                (None, Value::Int(3)),
            ],
            vec![
                (None, Value::Int(1)),
                (None, Value::Int(2)),
                (Some("b".into()), Value::Int(3)),
            ],
            vec![
                (Some("c".into()), Value::Int(1)),
                (Some("c".into()), Value::Int(2)),
            ],
        ] {
            assert!(matches!(
                bind_arguments(&signature, &defaults, args, &mut heap),
                Err(VmErrorKind::TypeError { .. })
            ));
        }
    }

    #[test]
    fn checked_defaults_and_iterators_trace_nested_heap_values() {
        let mut vm = Vm::new();
        let text = vm.heap.alloc_string("retained".into());
        let values = vm.heap.alloc_object(Object::List(vec![Value::Obj(text)]));
        let closure = vm.heap.alloc_object(Object::Closure {
            code: code("default"),
            upvalues: vec![],
            defaults: vec![Some(Value::Obj(values))],
            namespace: None,
        });
        vm.stack.push(Value::Obj(closure));
        vm.collect_garbage();
        assert_eq!(vm.heap.string(text), "retained");
        vm.stack.clear();
        vm.stack.push(Value::Obj(values));
        vm.heap.next_gc_threshold = 0;
        vm.exec(&Instruction {
            opcode: Opcode::GetIter,
            span: Span::new(1, 1, 0),
        })
        .unwrap();
        vm.collect_garbage();
        assert_eq!(vm.heap.string(text), "retained");
        // Advancing retains the iterator under the yielded heap value.
        vm.exec(&Instruction {
            opcode: Opcode::ForIter(0),
            span: Span::new(1, 1, 0),
        })
        .unwrap();
        assert_eq!(vm.stack.last(), Some(&Value::Obj(text)));
    }

    #[test]
    fn list_operations_root_aliases_and_failed_slice_is_atomic() {
        let mut vm = Vm::new();
        let text = vm.heap.alloc_string("retained".into());
        let values = vm.heap.alloc_object(Object::List(vec![Value::Obj(text)]));
        vm.globals.insert("alias".into(), Value::Obj(values));
        vm.stack.extend([Value::Obj(values), Value::Obj(values)]);
        vm.heap.next_gc_threshold = 0;
        vm.exec(&Instruction {
            opcode: Opcode::ListExtend,
            span: Span::new(1, 1, 0),
        })
        .unwrap();
        assert_eq!(
            vm.heap.get(values),
            &Object::List(vec![Value::Obj(text), Value::Obj(text)])
        );
        assert_eq!(vm.heap.string(text), "retained");
        let replacement = vm.heap.alloc_object(Object::List(vec![]));
        let before = vm.heap.get(values).clone();
        assert!(matches!(
            slice_write(
                &Value::Obj(values),
                &Value::None_,
                &Value::None_,
                &Value::Int(2),
                &Value::Obj(replacement),
                &mut vm.heap
            ),
            Err(VmErrorKind::ValueError { .. })
        ));
        assert_eq!(vm.heap.get(values), &before);
        vm.stack.clear();
        vm.stack.extend([
            Value::Obj(values),
            Value::None_,
            Value::None_,
            Value::Int(-1),
        ]);
        vm.heap.next_gc_threshold = 0;
        vm.exec(&Instruction {
            opcode: Opcode::LoadSlice,
            span: Span::new(1, 1, 0),
        })
        .unwrap();
        vm.globals.remove("alias");
        vm.collect_garbage();
        assert_eq!(vm.heap.string(text), "retained");
    }

    fn code(name: &str) -> Rc<CodeObject> {
        Rc::new(CodeObject {
            name: name.to_string(),
            instructions: Vec::new(),
            constants: Vec::new(),
            globals: Vec::new(),
            locals: Vec::new(),
            upvalues: Vec::new(),
            nested: Vec::new(),
            local_count: 0,
            param_count: 0,
            signature: None,
            calls: Vec::new(),
        })
    }

    #[cfg(test)]
    impl Heap {
        fn object_count(&self) -> usize {
            self.objects.len()
        }
        fn live_count(&self) -> usize {
            self.objects.len() - self.free_list.len()
        }
        fn string(&self, r: GcRef) -> &str {
            match self.get(r) {
                Object::String(s) => s,
                _ => panic!("not a string"),
            }
        }
    }

    #[test]
    fn heap_alloc_and_read_string() {
        let mut heap = Heap::new();
        let r = heap.alloc_string("hello".into());
        assert_eq!(heap.string(r), "hello");
        assert_eq!((heap.object_count(), heap.live_count()), (1, 1));
    }

    #[test]
    fn unrooted_strings_are_collected() {
        let mut heap = Heap::new();
        let _a = heap.alloc_string("a".into());
        let _b = heap.alloc_string("b".into());
        heap.collect(std::iter::empty());
        assert_eq!(heap.live_count(), 0);
        // The freed slots are reused, not grown.
        let count_before = heap.object_count();
        let c = heap.alloc_string("c".into());
        assert_eq!(heap.object_count(), count_before);
        assert_eq!(heap.string(c), "c");
    }

    #[test]
    fn string_reachable_from_stack_survives() {
        let mut vm = Vm::new();
        let r = vm.heap.alloc_string("keep".into());
        vm.heap.alloc_string("drop".into());
        vm.stack.push(Value::Obj(r));
        vm.collect_garbage();
        assert_eq!(vm.heap.live_count(), 1);
        assert_eq!(vm.heap.string(r), "keep");
    }

    #[test]
    fn string_reachable_from_local_slot_survives() {
        let mut vm = Vm::new();
        let r = vm.heap.alloc_string("keep".into());
        vm.heap.alloc_string("drop".into());
        vm.frames.push(Frame {
            code: code("f"),
            ip: 0,
            stack_base: 0,
            locals: vec![Value::Obj(r)],
            upvalues: Vec::new(),
            is_module: false,
            namespace: None,
            importing: None,
            pending_instance: None,
            class_namespaces: Vec::new(),
            handlers: Vec::new(),
            active_exceptions: Vec::new(),
            pending_return: None,
            pending_jump: None,
            pending_error: None,
            contexts: Vec::new(),
        });
        vm.collect_garbage();
        assert_eq!(vm.heap.live_count(), 1);
        assert_eq!(vm.heap.string(r), "keep");
    }

    #[test]
    fn string_reachable_from_globals_survives() {
        let mut vm = Vm::new();
        let r = vm.heap.alloc_string("keep".into());
        vm.heap.alloc_string("drop".into());
        vm.globals.insert("s".into(), Value::Obj(r));
        vm.collect_garbage();
        assert_eq!(vm.heap.live_count(), 1);
        assert_eq!(vm.heap.string(r), "keep");
    }

    #[test]
    fn unrooted_string_is_reclaimed() {
        let mut vm = Vm::new();
        let dead = vm.heap.alloc_string("dead".into());
        vm.collect_garbage();
        assert_eq!(vm.heap.live_count(), 0);
        // The slot is recycled for the next allocation.
        let alive = vm.heap.alloc_string("alive".into());
        assert_eq!(alive, dead);
        assert_eq!(vm.heap.string(alive), "alive");
    }

    #[test]
    fn threshold_crossing_triggers_and_resets() {
        let mut heap = Heap::new();
        assert!(!heap.should_collect());
        let mut refs = Vec::new();
        for i in 0..2000 {
            refs.push(heap.alloc_string(format!("{i:>4}")));
        }
        assert!(heap.should_collect());
        heap.collect(refs.into_iter().map(Value::Obj));
        assert!(!heap.should_collect());
        assert_eq!(heap.live_count(), 2000);
    }

    // -- M3: closure/upvalue GC -----------------------------------------------

    #[test]
    fn closure_with_closed_upvalue_keeps_string_alive() {
        let mut vm = Vm::new();
        let s = vm.heap.alloc_string("keep".into());
        vm.heap.alloc_string("drop".into());
        let uv = vm.heap.alloc_object(Object::Upvalue {
            open: None,
            closed: Value::Obj(s),
        });
        let cl = vm.heap.alloc_object(Object::Closure {
            defaults: Vec::new(),
            namespace: None,
            code: code("c"),
            upvalues: vec![uv],
        });
        vm.stack.push(Value::Obj(cl));
        vm.collect_garbage();
        assert_eq!(vm.heap.live_count(), 3); // string + upvalue + closure
        assert_eq!(vm.heap.string(s), "keep");
    }

    #[test]
    fn closure_with_open_upvalue_keeps_string_alive() {
        let mut vm = Vm::new();
        let s = vm.heap.alloc_string("keep".into());
        vm.heap.alloc_string("drop".into());
        vm.frames.push(Frame {
            code: code("f"),
            ip: 0,
            stack_base: 0,
            locals: vec![Value::Obj(s)],
            upvalues: Vec::new(),
            is_module: false,
            namespace: None,
            importing: None,
            pending_instance: None,
            class_namespaces: Vec::new(),
            handlers: Vec::new(),
            active_exceptions: Vec::new(),
            pending_return: None,
            pending_jump: None,
            pending_error: None,
            contexts: Vec::new(),
        });
        let uv = vm.heap.alloc_object(Object::Upvalue {
            open: Some((0, 0)),
            closed: Value::None_,
        });
        let cl = vm.heap.alloc_object(Object::Closure {
            defaults: Vec::new(),
            namespace: None,
            code: code("c"),
            upvalues: vec![uv],
        });
        vm.stack.push(Value::Obj(cl));
        vm.collect_garbage();
        assert_eq!(vm.heap.live_count(), 3);
    }

    #[test]
    fn open_upvalue_is_rooted_by_the_list() {
        let mut vm = Vm::new();
        let s = vm.heap.alloc_string("keep".into());
        vm.frames.push(Frame {
            code: code("f"),
            ip: 0,
            stack_base: 0,
            locals: vec![Value::Obj(s)],
            upvalues: Vec::new(),
            is_module: false,
            namespace: None,
            importing: None,
            pending_instance: None,
            class_namespaces: Vec::new(),
            handlers: Vec::new(),
            active_exceptions: Vec::new(),
            pending_return: None,
            pending_jump: None,
            pending_error: None,
            contexts: Vec::new(),
        });
        let uv = vm.heap.alloc_object(Object::Upvalue {
            open: Some((0, 0)),
            closed: Value::None_,
        });
        vm.open_upvalues.push(uv);
        vm.collect_garbage();
        assert_eq!(vm.heap.live_count(), 2); // string + upvalue
        assert_eq!(vm.heap.string(s), "keep");
    }

    #[test]
    fn unrooted_closure_is_collected() {
        let mut vm = Vm::new();
        let s = vm.heap.alloc_string("dead".into());
        let uv = vm.heap.alloc_object(Object::Upvalue {
            open: None,
            closed: Value::Obj(s),
        });
        let _cl = vm.heap.alloc_object(Object::Closure {
            defaults: Vec::new(),
            namespace: None,
            code: code("c"),
            upvalues: vec![uv],
        });
        vm.collect_garbage();
        assert_eq!(vm.heap.live_count(), 0);
    }

    // -- M5: container GC -------------------------------------------------------

    #[test]
    fn list_roots_its_elements() {
        let mut vm = Vm::new();
        let s = vm.heap.alloc_string("keep".into());
        vm.heap.alloc_string("drop".into());
        let lst = vm.heap.alloc_object(Object::List(vec![Value::Obj(s)]));
        vm.stack.push(Value::Obj(lst));
        vm.collect_garbage();
        assert_eq!(vm.heap.live_count(), 2); // list + string
        assert_eq!(vm.heap.string(s), "keep");
    }

    #[test]
    fn unrooted_list_and_contents_are_collected() {
        let mut vm = Vm::new();
        let s = vm.heap.alloc_string("dead".into());
        let _lst = vm.heap.alloc_object(Object::List(vec![Value::Obj(s)]));
        vm.collect_garbage();
        assert_eq!(vm.heap.live_count(), 0);
    }

    #[test]
    fn dict_roots_its_values() {
        let mut vm = Vm::new();
        let s = vm.heap.alloc_string("keep".into());
        vm.heap.alloc_string("drop".into());
        let d = vm.heap.alloc_object(Object::Dict(
            [(KeyRep::Int(1), Value::Obj(s))].into_iter().collect(),
        ));
        vm.stack.push(Value::Obj(d));
        vm.collect_garbage();
        assert_eq!(vm.heap.live_count(), 2); // dict + string
        assert_eq!(vm.heap.string(s), "keep");
    }

    #[test]
    fn list_holding_list_roots_the_subgraph() {
        let mut vm = Vm::new();
        let s = vm.heap.alloc_string("keep".into());
        let inner = vm.heap.alloc_object(Object::List(vec![Value::Obj(s)]));
        let outer = vm.heap.alloc_object(Object::List(vec![Value::Obj(inner)]));
        vm.stack.push(Value::Obj(outer));
        vm.collect_garbage();
        assert_eq!(vm.heap.live_count(), 3); // outer + inner + string
        assert_eq!(vm.heap.string(s), "keep");
    }

    #[test]
    fn cyclic_list_containing_itself_survives() {
        let mut vm = Vm::new();
        let a = vm.heap.alloc_object(Object::List(Vec::new()));
        let b = vm.heap.alloc_object(Object::List(Vec::new()));
        match vm.heap.get_mut(a) {
            Object::List(e) => e.push(Value::Obj(b)),
            _ => unreachable!(),
        }
        match vm.heap.get_mut(b) {
            Object::List(e) => e.push(Value::Obj(a)),
            _ => unreachable!(),
        }
        vm.stack.push(Value::Obj(a));
        vm.collect_garbage();
        assert_eq!(vm.heap.live_count(), 2); // the cycle survives as a whole
    }

    #[test]
    fn dict_holding_list_roots_both() {
        let mut vm = Vm::new();
        let lst = vm.heap.alloc_object(Object::List(vec![Value::Int(1)]));
        let d = vm.heap.alloc_object(Object::Dict(
            [(KeyRep::Str("k".into()), Value::Obj(lst))]
                .into_iter()
                .collect(),
        ));
        vm.stack.push(Value::Obj(d));
        vm.collect_garbage();
        assert_eq!(vm.heap.live_count(), 2); // dict + list
    }

    // -- M6: tuple GC ----------------------------------------------------------

    #[test]
    fn tuple_roots_its_elements() {
        let mut vm = Vm::new();
        let s = vm.heap.alloc_string("keep".into());
        vm.heap.alloc_string("drop".into());
        let t = vm.heap.alloc_object(Object::Tuple(vec![Value::Obj(s)]));
        vm.stack.push(Value::Obj(t));
        vm.collect_garbage();
        assert_eq!(vm.heap.live_count(), 2); // tuple + string
        assert_eq!(vm.heap.string(s), "keep");
    }

    #[test]
    fn unrooted_tuple_and_contents_are_collected() {
        let mut vm = Vm::new();
        let s = vm.heap.alloc_string("dead".into());
        let _t = vm.heap.alloc_object(Object::Tuple(vec![Value::Obj(s)]));
        vm.collect_garbage();
        assert_eq!(vm.heap.live_count(), 0);
    }

    #[test]
    fn tuple_in_dict_is_kept_as_key_and_value() {
        // Tuple keys own their data (nothing to trace); tuple *values* are
        // traced like any container element.
        let mut vm = Vm::new();
        let s = vm.heap.alloc_string("keep".into());
        let t = vm.heap.alloc_object(Object::Tuple(vec![Value::Obj(s)]));
        let d = vm.heap.alloc_object(Object::Dict(
            [(KeyRep::Tuple(vec![KeyRep::Int(1)]), Value::Obj(t))]
                .into_iter()
                .collect(),
        ));
        vm.stack.push(Value::Obj(d));
        vm.collect_garbage();
        assert_eq!(vm.heap.live_count(), 3); // dict + tuple + string
        assert_eq!(vm.heap.string(s), "keep");
    }

    #[test]
    fn tuple_holding_list_holding_tuple_cycle_survives() {
        let mut vm = Vm::new();
        let t = vm.heap.alloc_object(Object::Tuple(Vec::new()));
        let l = vm.heap.alloc_object(Object::List(vec![Value::Obj(t)]));
        match vm.heap.get_mut(t) {
            Object::Tuple(e) => e.push(Value::Obj(l)),
            _ => unreachable!(),
        }
        vm.stack.push(Value::Obj(t));
        vm.collect_garbage();
        assert_eq!(vm.heap.live_count(), 2); // the cycle survives as a whole
    }
}
