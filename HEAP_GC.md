# ApplePie Heap/GC Design with Lambdas and Rust Integration

## Overview

This document extends the previous garbage collector design to integrate concretely with ApplePie’s current Rust codebase and to define how lambdas/closures are supported using the new heap and GC. ApplePie already has a stack-based bytecode VM, frames, globals, a simple `Object` v1 enum, and a pipeline of crates such as `applepie-bytecode`, `applepie-compiler`, `applepie-vm`, and `applepie-ffi`. Milestone 2 introduces heap-allocated composite data structures and first-class functions/closures, which require a tracing GC and an object model capable of representing captured environments.[^1]

The design keeps the GC as an exact, stop-the-world, non-moving mark-and-sweep collector over a Rust arena with stable generational handles, and uses Lua/clox-style upvalues to represent captured locals. Lambdas are treated as syntactic sugar for nested `def` functions compiled to closures, and the GC is responsible for collecting both closures and their upvalues when no longer reachable.[^2][^3][^4][^5][^1]

## Current Runtime Constraints

From the existing design doc and implementation phases, ApplePie currently has:

- A hand-rolled parser producing an AST with `FunctionDef` nodes, lowered `for` loops, and a simple expression/statement grammar.
- A symbol resolver that assigns local and global slots per function, producing `CodeObject`s with `names` and `local_count` metadata.
- A compiler that emits bytecode with opcodes such as `LOAD_CONST`, `LOAD_FAST`, `STORE_FAST`, `LOAD_GLOBAL`, `STORE_GLOBAL`, `CALL_FUNCTION`, and `RETURN_VALUE`.
- A VM with a value stack, frame stack, built-ins `print` and `len`, and an `Object` v1 enum for runtime values (ints, floats, bools, strings, None).
- A CLI and REPL built around a persistent `Vm`, plus a staticlib/XCFramework embedding path for iOS/macOS via `applepie-ffi`.

Milestone 1 does not have heap-allocated containers, closures, or GC; memory is managed by Rust lifetimes and simple `Rc` handles for strings. Milestone 2 upgrades this to a unified heap and GC subsystem while preserving the existing crate boundaries.

## High-Level Heap/GC Plan

The GC plan remains:

- A single heap arena storing all GC-managed objects (strings, lists, dicts, tuples, closures, upvalues, modules, exceptions).[^6]
- Exact mark-and-sweep collection driven by explicit root enumeration from the VM, frames, globals, module registry, open upvalues, exception state, and host pins.[^7][^1]
- Stable generational handles for heap objects (e.g., using `slotmap`) so `Value` can hold a copyable `ObjRef` for heap-backed values and the FFI can pass opaque handles to Swift safely.[^8][^6]
- Stop-the-world collection at allocation-triggered safe points, tuned by byte thresholds and optional debug modes.[^9][^1]

This is extended here with concrete Rust types, crate integration steps, and lambda/closure support.

## Rust Value and Heap Types

### New `Value` enum in `applepie-vm`

`Object` v1 is replaced by a richer `Value` enum that distinguishes inline scalars from heap objects:

```rust
// applepie-vm/src/value.rs

new_key_type! { pub struct ObjRef; }

#[derive(Clone)]
pub enum Value {
    Int(i64),
    Float(f64),
    Bool(bool),
    None,
    Obj(ObjRef),     // heap-backed composite
    Function(FuncId),// compiled function
    Builtin(BuiltinId),
}
```

This is introduced in a staged way: initially only strings and then containers move to `Obj`, while existing numeric/boolean values continue to use the old `Object` v1 path.

### Heap and Object Model in `applepie-vm`

A new `heap` module defines the GC-managed arena and object taxonomy:

```rust
// applepie-vm/src/heap.rs

use slotmap::{SlotMap, SecondaryMap};

new_key_type! { pub struct ObjRef; }

struct Heap {
    objects: SlotMap<ObjRef, GcBox>,
    gray_stack: Vec<ObjRef>,
    bytes_allocated: usize,
    next_gc: usize,
    interned_strings: HashMap<String, ObjRef>,
    pinned: SecondaryMap<ObjRef, u32>,
}

struct GcBox {
    header: Header,
    kind: HeapObject,
}

struct Header {
    marked: bool,
    size_bytes: u32,
    kind_tag: ObjectTag,
}

enum HeapObject {
    Str(GcStr),
    List(GcList),
    Tuple(GcTuple),
    Dict(GcDict),
    Closure(GcClosure),
    Upvalue(GcUpvalue),
    Module(GcModule),
    Exception(GcException),
}
```

Each `HeapObject` variant contains only Rust-owned structures (e.g., `Vec<Value>` for `GcList`), and each variant implements a `Trace` trait that enumerates its child `Value`s and `ObjRef`s.[^10][^1]

### Example Heap Object Variants

```rust
struct GcStr {
    text: String,
    hash: Option<u64>,
}

struct GcList {
    elements: Vec<Value>,
}

struct GcTuple {
    elements: Vec<Value>,
}

struct GcDict {
    entries: HashMap<KeyRep, Value>,
}

struct GcModule {
    name: String,
    globals: HashMap<String, Value>,
}

struct GcException {
    kind: ExceptionKind,
    message: ObjRef, // interned string
    payload: Option<Value>,
}
```

`KeyRep` is restricted initially to hashable, immutable types (ints, floats, bools, interned strings, and tuples of hashable elements), matching Python’s notion of hashable dict keys. These structures live in `applepie-vm` where the VM already knows about `Value` and frame layouts.[^11][^12]

## Upvalues and Closures for Lambdas

### Upvalue Representation

Closures are compiled from nested function definitions and lambdas, and they capture variables from enclosing scopes. ApplePie uses an upvalue model inspired by Lua and clox: each captured variable is represented as an upvalue object that either points to a frame slot (open) or stores a closed value.[^13][^5][^2]

```rust
// applepie-vm/src/closure.rs

pub type FrameId = u32;

pub enum UpvalueState {
    Open { frame: FrameId, slot: u16 },
    Closed(Value),
}

pub struct GcUpvalue {
    state: UpvalueState,
}

pub struct GcClosure {
    function: FuncId,
    upvalues: Vec<ObjRef>,
}
```

`GcUpvalue` objects live on the heap, and closures hold a vector of upvalue object handles. While the defining function’s frame is active, upvalues point into that frame; once the frame exits, any upvalues still referencing it are *closed* by copying the slot’s `Value` into the `Closed` variant and updating the state.[^5][^2]

### Python Lambda Grammar and Semantics

Lambda syntax and semantics follow Python exactly:

- Grammar: `lambda parameters: expression` with the same parameter rules as Python (subject to the subset of parameter forms ApplePie supports).[^12][^11]
- Lambdas are expression-only; the body compiles to a single expression result, which becomes the implicit return value of the generated function.[^11]
- Semantics: lambdas close over **variables**, not values, matching Python’s closure semantics. The upvalue implementation ensures the captured name refers to the same logical variable seen by nested functions, with open-upvalue references into active frames and closed values after frame exit.[^4][^2]

Lambdas are compiled to internal anonymous functions in the same `Program::functions` table as `def`-defined functions, with upvalue descriptors identifying captured names.

### Compiler Changes for Lambdas and Closures

Lambda syntax (e.g., `lambda x: x + 1`) is lowered to an internal `FunctionDef` with an anonymous name and its own scope. The existing symbol resolver already knows how to track which locals live in which function; Milestone 2 extends it to identify captured variables:[^14]

- For nested functions/lambdas, any reference to a name defined in an outer function becomes an upvalue.
- The compiler records per-function upvalue metadata: which outer function and which local slot each upvalue refers to.
- `FuncId` carries the number and description of upvalues so the VM can allocate `GcClosure` objects with correctly wired upvalues.

Bytecode changes:

- A new opcode `MAKE_CLOSURE` takes a function index and an array of upvalue descriptors, creates a `GcClosure`, and pushes `Value::Obj(ObjRef)` for the closure.[^1][^2]
- New opcodes `GET_UPVALUE` and `SET_UPVALUE` load and store captured variables via the upvalue array instead of frame locals.[^2][^5]
- A new opcode `CLOSE_UPVALUES` closes any open upvalues that point into the current frame, and is emitted wherever the compiler previously emitted `POP` on a local that might be captured, similar to clox’s `OP_CLOSE_UPVALUE`.[^1][^2]

This is consistent with Lua’s and clox’s closure implementation and fits neatly into the existing bytecode pipeline.[^4][^2]

### VM Changes to Support Lambdas

The VM must track open upvalues and close them when frames exit:

```rust
// applepie-vm/src/vm.rs

pub struct Frame {
    pub id: FrameId,
    pub code: CodeObject,
    pub ip: usize,
    pub locals: Vec<Value>,
}

pub struct Vm {
    pub stack: Vec<Value>,
    pub frames: Vec<Frame>,
    pub open_upvalues: Vec<ObjRef>,
    pub heap: Heap,
    // globals, modules, exception_state, etc.
}
```

Key behaviors:

- When executing `MAKE_CLOSURE`, the VM:
  - Looks up the function’s upvalue descriptors.
  - For each descriptor, either reuses an existing open upvalue pointing at the same frame+slot or allocates a new `GcUpvalue` with `UpvalueState::Open`.
  - Allocates a `GcClosure` heap object and pushes `Value::Obj` pointing to it.[^2][^1]

- When executing `GET_UPVALUE`/`SET_UPVALUE`, the VM:
  - Fetches the closure currently bound to the frame (e.g., from the callee descriptor).
  - Indexes into the upvalues array and either reads/writes the frame slot (open state) or the closed `Value` (closed state).[^5][^2]

- When executing `CLOSE_UPVALUES` or unwinding a frame, the VM:
  - Walks `open_upvalues` and finds any whose `UpvalueState::Open` points at the frame being exited.
  - For each, reads the referenced local from the frame’s `locals` vector and replaces the upvalue’s state with `UpvalueState::Closed(value)`.

This ensures that lambdas and nested functions can outlive their defining frame safely, while still using fast stack locals in the common case where functions are not captured.[^3][^2]

## GC Integration with Closures and Upvalues

### Upvalues and Closure Objects as Heap Nodes

GcUpvalue and GcClosure are both heap-managed objects and must participate fully in GC:

- The `Trace` implementation for `GcUpvalue`:
  - If `Open`, marks nothing itself (the frame is a root) but its presence in the open-upvalue list keeps the upvalue object itself live.
  - If `Closed`, traces the stored `Value`.[^3][^1]

- The `Trace` implementation for `GcClosure`:
  - Marks the underlying function object/descriptor.
  - Marks each upvalue object via its `ObjRef`.

This exactly matches the clox and Lua designs, where closures hold an array of upvalues, and upvalues either point to stack slots or heap storage.[^4][^1][^2]

### Roots: Open Upvalues and Call Stack

The GC’s root enumeration must include:

- VM stack: all `Value`s.
- Frames: every `locals` vector element.
- Globals and module registries.
- `open_upvalues`: each entry is a direct heap reference that must be marked.[^3][^1]

During marking, the collector will:

- Mark all `Value::Obj` references on the stack and in frames.
- Mark all closures reachable from these values, and recursively their upvalues.
- Mark all upvalues reachable directly from the `open_upvalues` list.[^1]

This ensures that lambdas and their captured environments are kept alive as long as they are reachable either from the stack, from globals, or from other heap objects.

### Closing Upvalues and GC Safety

When a frame exits, the VM closes upvalues pointing into it. GC safety requires that:

- The close operation copies the current `Value` into the upvalue’s `Closed` field **before** the frame’s locals vector is discarded.
- `open_upvalues` is updated to remove or update references to those upvalues.

Because GC only runs at allocation-triggered safe points and during explicit calls, and because frame unwinding is itself a well-defined safe point, closing upvalues is atomic relative to GC.

The collector never sees an upvalue that points into a destroyed frame, because the frame is only discarded after all upvalues pointing into it have been closed.[^5][^2]

## GC Implementation Steps in the Current Crate Layout

### Step 1: Introduce `Value` and Heap Types

In `applepie-vm`:

1. Replace `Object` v1 with the new `Value` enum and update opcode implementations to operate on `Value`.
2. Add the `heap` module with `Heap`, `GcBox`, `Header`, `HeapObject`, and per-type structures.
3. Introduce `Trace` and `Tracer` traits for child enumeration.[^1]

In `applepie-bytecode` and `applepie-compiler`:

4. Ensure opcodes that manipulate runtime values (`LOAD_CONST`, `CALL_FUNCTION`, etc.) work with the new `Value` representation.
5. Add opcodes `MAKE_CLOSURE`, `GET_UPVALUE`, `SET_UPVALUE`, `CLOSE_UPVALUES`.[^2]

### Step 2: Implement GC Mark/Sweep

In `applepie-vm`:

1. Implement `Heap::alloc_object(kind: HeapObject) -> ObjRef` that:
   - Wraps `kind` in a `GcBox` with a header.
   - Inserts into `objects` slotmap.
   - Updates `bytes_allocated` and triggers `collect()` when exceeding `next_gc`.[^9][^1]

2. Implement `Vm::mark_roots(&mut self)` that:
   - Walks `stack`, `frames`, globals, modules, exception state, and `open_upvalues`, calling `Tracer::mark_value` or `mark_obj` as appropriate.[^7][^1]

3. Implement `Heap::trace_references()` using `gray_stack` and `Trace` implementations on each `HeapObject` variant.[^15][^1]

4. Implement `Heap::sweep()` that:
   - Iterates over `objects`.
   - Frees unmarked entries, unlinks interned-string and pinned entries, and resets marks for survivors.[^6][^7][^1]

5. Wire `Vm::collect_gc()` into allocation helpers and optional debug hooks.

### Step 3: Integrate Lambdas and Closures in Compiler and VM

In `applepie-compiler`:

1. Extend the symbol resolver to compute upvalue metadata for nested functions and lambdas.
2. Represent lambdas as anonymous `FunctionDef` nodes with their own symbol tables.
3. Emit `MAKE_CLOSURE` with function id and upvalue descriptors where nested functions or lambdas appear.
4. Emit `GET_UPVALUE`/`SET_UPVALUE` for accesses to captured variables instead of `LOAD_FAST`/`STORE_FAST`.[^14]
5. Emit `CLOSE_UPVALUES` at function exit and at any point where a captured variable’s lifetime ends.

In `applepie-vm`:

6. Implement `MAKE_CLOSURE`, `GET_UPVALUE`, `SET_UPVALUE`, and `CLOSE_UPVALUES` opcode handlers using `GcClosure` and `GcUpvalue`.[^2]
7. Maintain `open_upvalues` as closures are created and frames are unwound.

### Step 4: FFI Pinning and iOS Integration

In `applepie-ffi`:

1. Expose opaque `ObjRef` handles or wrapper structs to Swift.
2. Provide `applepie_pin(handle)` / `applepie_unpin(handle)` functions that adjust the `pinned` map in `Heap`, treating pinned objects as GC roots.[^16][^8]
3. Ensure FFI functions that return heap-backed values pin them before returning, and require the host to unpin when done.

This keeps the GC non-moving and safe relative to iOS embedding, matching staticlib/XCFramework patterns used by other Rust-on-iOS projects.[^8]

## GC/Lambda Interaction Tests

Integration tests should cover:

- Simple lambdas capturing locals, called after the outer function returns, verifying closure semantics and GC collection of unused closures and upvalues.[^1][^2]
- Nested closures capturing shared upvalues, ensuring shared captured state is collected only when the last closure is unreachable.[^4][^5]
- Lists/dicts/tuples containing closures and lambdas; GC should collect entire subgraphs when they fall out of scope.
- Exception handling involving closures, verifying that upvalues and closures referenced in traceback or exception payloads remain reachable while needed.

Stress tests:

- `DEBUG_STRESS_GC`: collect on every allocation to catch missing roots or untraced children.[^9][^1]
- Large cyclic graphs involving containers and closures, verifying memory stabilizes after GC.

## Summary

This extended design keeps ApplePie’s heap/GC architecture as a simple exact mark-and-sweep, but now grounded in the current Rust crate structure and enriched with a full upvalue-based closure model for lambdas. Lambdas use Python’s `lambda parameters: expression` syntax and close over variables exactly like Python, while dict keys follow Python’s hashable-type policy for safe, predictable lookup semantics. The GC traces closures, upvalues, and all heap-backed containers just like MicroPython and Lua trace their own closure graphs, and the implementation steps provide a concrete path from the existing M1 code to the M2 runtime in a way that preserves iOS compatibility, stable FFI handles, and safe memory management.[^17][^12][^11][^4][^2][^1]

---

## References

1. [Garbage Collection](https://craftinginterpreters.com/garbage-collection.html) - When an upvalue is closed, it contains a reference to the closed-over value. Since the value is no l...

2. [Closures](https://craftinginterpreters.com/closures.html) - An upvalue refers to a local variable in an enclosing function. Every closure maintains an array of ...

3. [Crafting Interpreters | Ogorod](https://ogorod.agentcooper.io/books/technical/crafting-interpreters) - Personal digital garden

4. [Functions, Closures, and Upvalues | lichuang/Lua-Source ...](https://deepwiki.com/lichuang/Lua-Source-Internal/5.2-functions-closures-and-upvalues) - This document provides a comprehensive examination of Lua's function implementation, including how f...

5. [Lua Closure Walkthough](https://jbush001.github.io/2017/01/12/lua-closure-walkthrough.html) - In the last post I described a challenge with implementing closures that capture by reference.

6. [Crate slotmap - Rust](https://shadow.github.io/docs/rust/slotmap/index.html) - slotmap

7. [Tracing garbage collection](https://en.wikipedia.org/wiki/Tracing_garbage_collection) - mark-and-don't-sweep entire 'root set' and marks each object that is pointed to by a root as being '...

8. [Integrating Rust with iOS: Mastering FFI for Seamless ...](https://softwarepatternslexicon.com/rust/mobile-development-with-rust/integrating-rust-with-ios-ffi/) - Explore methods for integrating Rust code into iOS applications using the Foreign Function Interface...

9. [How Garbage Collection works in Crafting Interpreters](https://timmastny.com/blog/garbage-collection-crafting-interpreters/)

10. [A Tour of Safe Tracing GC Designs in Rust](http://manishearth.github.io/blog/2021/04/05/a-tour-of-safe-tracing-gc-designs-in-rust/) - Tracing garbage collection is the kind which keeps track of which heap objects are directly reachabl...

11. [gc — Garbage Collector interface](https://docs.python.org/3/library/gc.html) - This module provides an interface to the optional garbage collector. It provides the ability to disa...

12. [Garbage Collection in Python Explained](https://builtin.com/articles/garbage-collection-in-python) - Yes, in CPython, using the gc.collect() function from the gc module can “stop the world.” This means...

13. [GitHub - toffan/clox: C implementation of *Crafting Interpreters* by Robert Nystrom.](https://github.com/toffan/clox) - C implementation of *Crafting Interpreters* by Robert Nystrom. - toffan/clox

14. [from objfuncs to objclosures](https://linisnil.com/posts/crafting-interpreters-25-2-compiler-upvalues/)

15. [Mark & Sweep — Garbage Collection · Subroute](https://subroute.dev/topics/garbage-collection/mark-sweep) - Trace from the roots, mark everything reachable, then sweep the rest. The tracing collector in its p...

16. [application-services/megazords/ios-rust/build-xcframework.sh at main · mozilla/application-services](https://github.com/mozilla/application-services/blob/main/megazords/ios-rust/build-xcframework.sh) - Firefox Application Services. Contribute to mozilla/application-services development by creating an ...

17. [Memory Management and Garbage Collection | lvgl/lv_micropython | DeepWiki](https://deepwiki.com/lvgl/lv_micropython/2.3-memory-management-and-garbage-collection) - This document describes the memory management and garbage collection (GC) system in MicroPython. It ...


