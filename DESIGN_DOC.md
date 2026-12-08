## Overview and Goals

> Historical M1/M2 runtime design. For the current standalone analyser
> direction and mandatory analyser/LSP iOS build boundary, see
> [README.md](README.md). The current runtime/checker convergence plan is
> [M49](M49.md).

This document scopes Milestones 1 and 2 for ApplePie, a small, embeddable Python-like scripting language implemented in Rust, positioned as a lighter, memory-safer alternative to MicroPython. The runtime must run on **macOS and iOS** (device and simulator), which is a hard architectural constraint carried through every decision below, not an afterthought. The language is Python-inspired but not a strict CPython-compatible subset; grammar and parser are **hand-rolled**, deliberately avoiding heavyweight CPython-grammar-faithful crates in favor of a smaller, purpose-built implementation. A lightweight, non-incremental static type checker (informed by Python 3.14 semantics) is included as part of Milestone 2 scope.

Design references pull from two proven but architecturally different systems: MicroPython (C, ~50 kSLoC core interpreter, tagged-pointer object model, stack-based VM, cross-compiler for frozen bytecode), and RustPython (pure-Rust CPython-alike, `Rc<RefCell<PyObject>>` object model, LALRPOP-generated parser, stack-based frame VM).[^1][^2][^3][^4][^5][^6]

## Platform Constraint: No JIT, Ever

The single most important constraint on this project is that **iOS forbids apps from mapping writable+executable memory pages**, so any runtime code generation will be killed by the sandbox on real devices; this is only permitted inside Apple's own WKWebView/JavaScriptCore process, which third-party apps cannot use for their own interpreters. This is not a Milestone-specific limitation — it is a permanent architectural rule: ApplePie will always be a pure bytecode interpreter with no JIT/native-codegen path, mirroring how MicroPython, CPython-on-iOS, LuaJIT-in-interpreter-mode, and Dart-in-interpreter-mode all operate on iOS. This validates rather than complicates the VM design below.[^7][^8][^9][^10]

## Cross-Platform Build Targets

| Target | Rust triple | Notes |
|---|---|---|
| macOS (Apple Silicon) | `aarch64-apple-darwin` | Tier 2, needs Xcode Command Line Tools[^11] |
| iOS device | `aarch64-apple-ios` | Tier 2 without host tools; must cross-compile from a macOS host with Xcode 12+; static library only, since iOS disallows third-party dynamic libraries[^12][^13] |
| iOS Simulator | `aarch64-apple-ios-sim` / `x86_64-apple-ios` | Needed for local dev/testing without a physical device[^12][^14] |

Building for iOS/macOS targets requires a macOS host with Xcode. Since all Apple targets under consideration are arm64, `cargo-lipo`/`lipo` cannot fuse them — `lipo` refuses two same-arch slices — so the embedding artifact is an **XCFramework** (`xcodebuild -create-xcframework`), which legally holds arm64 device and simulator slices from different platforms; this is the modern standard for Rust-in-iOS projects and is what `scripts/build-staticlib.sh` produces. The resulting static `.a` library links into a Swift/Xcode project via a C-compatible FFI bridging header generated with `cbindgen`, the pattern used by Mozilla's own Rust-on-iOS work. This FFI/bridging layer is a thin wrapper crate (`applepie-ffi`) kept separate from the core interpreter, which stays platform-agnostic and `no_std`-portable for embedded use later.[^13][^11][^15][^16]

## Architectural Pipeline

The pipeline is: **source → lexer → parser/AST → symbol table → compiler → bytecode → VM**, implemented as discrete Rust crates for testability.[^2][^17]

| Stage | MicroPython | RustPython | ApplePie (this project) |
|---|---|---|---|
| Lexer | Hand-written tokenizer, interns identifiers/strings[^4] | Hand-coded lexer for indent/dedent rules[^2] | `logos`-generated DFA lexer plus manual indent/dedent post-processing[^18][^19] |
| Parser | Table-driven, single non-recursive function[^4] | LALRPOP (LR grammar generator)[^2][^5] | Hand-rolled recursive-descent parser (optionally aided by `chumsky` combinators for error recovery), deliberately smaller than CPython/Ruff grammars[^20] |
| Compiler | 3-4 AST passes, emits bytecode or native "viper" code[^4] | Single-pass AST-to-bytecode with symbol table pass[^2][^5] | Two-pass: symbol-table/scope resolution, then bytecode emission |
| Type checker | None (dynamic only) | None (dynamic only) | New: optional single-pass static checker (see below) |
| VM | Stack-based, tagged machine-word objects[^4] | Stack-based frame VM via `match`[^3][^21] | Stack-based VM, safe arena-based object model |

**Why hand-rolled over `ruff_python_parser`/`ruff_python_ast`:** those crates together total roughly 80,000-110,000 lines of Rust source once dependencies are included — larger than MicroPython's entire C core (~50K SLoC), directly working against the goal of a small runtime. They are also unversioned internal Ruff components without SemVer stability guarantees, requiring a git-pinned dependency or an unofficial third-party fork. Their AST is macro-generated and tightly coupled to full CPython grammar fidelity (match statements and full f-string grammar), which conflicts with ApplePie's intentionally reduced grammar. Staying hand-rolled with `logos` + a custom recursive-descent/`chumsky` parser keeps the whole project in the low thousands of lines.[^4][^22][^23][^24][^25][^26][^27]

**Why stack-based, not register-based VM:** register VMs pack more information per instruction but require a real compiler-side register allocator; MicroPython's own tracking issue on this concluded no one has seriously attempted it given the complexity-to-gain ratio. Wren's design rationale similarly treats stack-based bytecode as the right trade-off between performance and simplicity for a small, portable core — exactly the constraint iOS's no-JIT rule reinforces.[^28][^29]

**Object model:** favor a safe arena-of-objects (`Vec<Object>`/slotmap with tagged enum payloads) over MicroPython's unsafe tagged-pointer scheme, and over RustPython's `Rc<RefCell<PyObject>>` dynamic dispatch — the arena approach gives reasonable memory density without introducing `unsafe` code before the language has closures, and it composes cleanly with a later mark-and-sweep collector.[^21][^2][^4]

## Recommended Rust Dependencies

| Concern | Crate | Why |
|---|---|---|
| Lexing | `logos` | Derive-macro DFA lexer, ~1GB/s tokenization, `no_std`-friendly[^18][^19][^30] |
| Parsing | Hand-rolled recursive descent, optionally `chumsky` for combinator-based error recovery | Avoids pulling in CPython-grammar-scale crates; keeps error messages scripting-language-friendly[^20] |
| Memory allocation (no_std/embedded) | `talc` | `no_std`- and WASM-compatible allocator for a VM-managed heap independent of the host allocator — relevant under iOS sandboxing[^31] |
| Object arena | `slotmap` or `slab` | Stable-index arena storage for the M2 heap object model, avoiding `unsafe` use-after-free risk |
| Swift/iOS FFI | `cbindgen` + `#[no_mangle] extern "C"` | Generates the C header for the static library / Xcode bridging pattern[^16] |
| Cross-compilation tooling | `xcodebuild -create-xcframework` | Packages per-triple staticlibs into an XCFramework holding arm64 device + simulator slices; `cargo-lipo` is obsolete now that all Apple targets are arm64 (see platform section)[^16][^11] |

Explicitly avoided: `rustpython-parser`/`rustpython-vm` (heavyweight, CPython-grammar-faithful, defeats the small-runtime goal); `ruff_python_parser`/`ruff_python_ast` (see above); `PyO3` (requires linking against a CPython build, and no supported CPython build exists for iOS, making it a non-starter regardless of platform target); `nom` (better suited to binary formats than Python-like text grammars).[^3][^20][^32][^33]

## Milestone 1: Core Language Skeleton

Delivers a working end-to-end pipeline for a minimal expression-and-statement language, proving the crate architecture and cross-platform build matrix before investing in objects/classes.

**Scope:**
- Lexer (`logos`) covering identifiers, numeric/string literals, operators, keywords, comments, and Python-style indentation blocks (NEWLINE/INDENT/DEDENT via a manual post-lex pass).
- Hand-rolled recursive-descent parser producing an AST for: literals, expressions, assignment, `if`/`elif`/`else`, `while`, `for ... in range(...)`, `def` with positional args, `return`, and calls to built-ins (`print`, `len`).
- Symbol table pass distinguishing local/global scope per function frame.
- Bytecode compiler emitting a small, fixed instruction set (`LOAD_CONST`, `LOAD_NAME`, `STORE_NAME`, `BINARY_ADD/SUB/MUL/DIV`, `COMPARE`, `JUMP`, `JUMP_IF_FALSE`, `CALL_FUNCTION`, `RETURN_VALUE`) — deliberately smaller than CPython's ~120 opcodes.[^4]
- Stack-based VM: value stack, frame stack, fetch-decode-execute `match` loop, modeled on the RustPython/reference pattern.[^17][^3][^21]
- Object model v1: `enum Object { Int(i64), Float(f64), Bool(bool), Str(Rc<String>), None }` — no heap objects/classes yet. Every arithmetic/call opcode pattern-matches on this enum and raises a runtime `TypeError` on mismatch — ApplePie's baseline dynamic type checking, requiring no extra dependency.
- Error handling with line/column spans captured at lex time.
- **Cross-platform build matrix as an exit criterion**: all three Apple build triples (`aarch64-apple-darwin`, `aarch64-apple-ios`, `aarch64-apple-ios-sim`) must build and pass the test suite from day one, not discovered late. No CI is configured; the matrix is verified locally by `scripts/build-staticlib.sh`.[^16][^11]

**Explicitly out of scope for M1:** closures, classes/objects, modules/imports, exceptions, generators, list/dict types, static type checking, garbage collection.

**Exit criteria:** a script with nested `if`/`while`/`for` and recursive functions runs correctly through the full pipeline on all three Apple target triples, with a passing test suite covering the above constructs.

### M1 Detailed Design

#### Workspace & crate layout

A Cargo workspace of discrete crates so each pipeline stage is independently testable and the future iOS FFI shim can sit at the top without polluting the core. This is the shape M2's heap/GC and M2's type checker slot into.

| Crate | Responsibility | no_std posture |
|---|---|---|
| `applepie-token` | Token kinds + source spans (line/col) | `no_std`-clean |
| `applepie-lexer` | `logos` DFA + NEWLINE/INDENT/DEDENT post-pass | `logos` has a `std`-optional build |
| `applepie-ast` | AST node types + spans | `no_std`-clean |
| `applepie-parser` | Hand-rolled recursive descent | `no_std`-clean |
| `applepie-symbols` | Scope stack, local/global slot resolution | `no_std`-clean |
| `applepie-bytecode` | Opcode enum + `CodeObject` + disassembler | `no_std`-clean |
| `applepie-compiler` | AST → `CodeObject` (two passes) | `no_std`-clean |
| `applepie-vm` | Stack machine, `Object` v1, runtime errors | `no_std`-clean |
| `applepie-cli` | Host binary: run file / stdin / REPL | Host only |
| `applepie-ffi` | `extern "C"` bridge (staticlib) + `cbindgen` header for Swift/Xcode embedding[^16] | Host builds the header; archive is static |

P0 (scaffold) added `applepie-ffi` as the thin FFI wrapper the platform-constraint section already called for; it depends on the full core chain so building the static library for a target compiles every core crate for that target.

#### Grammar (M1 subset)

```
module        := statement*
statement     := simple_stmt | compound_stmt
simple_stmt   := assignment | expr_stmt | return_stmt
assignment    := IDENTIFIER '=' expression
return_stmt   := 'return' expression?            # only valid inside a function body
expr_stmt     := expression
compound_stmt := if_stmt | while_stmt | for_stmt | function_def
if_stmt       := 'if' expression ':' suite
                 ('elif' expression ':' suite)* ('else' ':' suite)?
while_stmt    := 'while' expression ':' suite
for_stmt      := 'for' IDENTIFIER 'in' 'range' '(' expression (',' expression (',' expression)?)? ')' ':' suite
function_def  := 'def' IDENTIFIER '(' (IDENTIFIER (',' IDENTIFIER)*)? ')' ':' suite
suite         := simple_stmt (NEWLINE)+
               | NEWLINE INDENT statement+ DEDENT
expression    := 'not' expression | comparison
comparison    := term (('=='|'!='|'<'|'<='|'>'|'>=') term)?   # chained comparisons rejected
term          := factor (('+'|'-') factor)*
factor        := unary (('*'|'/') unary)*
unary         := ('-' | primary)
primary       := literal | IDENTIFIER | '(' expression ')' | call
call          := IDENTIFIER '(' (expression (',' expression)*)? ')'
literal       := INT | FLOAT | STRING | 'True' | 'False' | 'None'
```

Intentional M1 reductions versus Python: only `range(...)` is iterable (see `for`-loop lowering below); calls are name-only (no method calls); no `global`/`nonlocal` (assignment inside a function binds a local, mirroring Python's default, and module-level assignments are global — a deliberate simplification to revisit in M2 with the module system); `%` and `//` are deferred so the operator set matches the M1 opcode list exactly.

**P2 deviations locked in by the implementation.** `not` is an expression-level prefix operator (binds looser than comparisons, matching Python), not a unary-factor operator as the table above suggested. Chained comparisons (`a < b < c`) are rejected with a dedicated error rather than flattened, keeping M1's AST small. `and`/`or` have no source form in M1 — `Expr::BoolOp` exists only as an internal node produced by the `for`-loop lowering.

#### Token set

| Token | Notes |
|---|---|
| `INT`, `FLOAT` | numeric literals, with implicit float type promotion on mixed arithmetic |
| `STRING` | single/double quotes, no f-strings or triple-quoted (M2) |
| `IDENTIFIER` | keywords recognized separately (`if/elif/else/while/for/in/def/return/not/True/False/None/range`) |
| `OP` | `+ - * / = == != < <= > >= ( ) , :` |
| `NEWLINE`, `INDENT`, `DEDENT` | synthesized by the post-lex pass; `INDENT`/`DEDENT` carry the count so the parser can enforce block consistency |

The `logos` DFA emits raw line tokens; a manual post-pass groups blank/comment-only lines, emits NEWLINE, and converts leading-space runs into INDENT/DEDENT with a per-line indent stack. Tabs are rejected (or count as an error) rather than mixed with spaces — a hard rule that avoids CPython's ambiguous tab-expansion behavior.

#### AST

Mirror node types: `Module(Stmt)`, `Stmt::{Assign, ExprStmt, Return, If, While, For, FunctionDef}`, `Expr::{Int, Float, Str, Bool, None_, Name, Unary, Binary, Compare, Call}`. Every node carries a `Span`. `For` is desugared by `lower_for_loops`, a standalone AST pass in `applepie-parser` (kept separable from the grammar so P3's symbol table consumes plain `While`).

**`for ... in range(...)` lowering.** Because M1's object model has no iterator objects, `for i in range(a, b, c)` lowers at AST level to while-loop form with fresh temporaries so the range bounds are evaluated exactly once:

```
_t0 = a; _t1 = b; _t2 = c (or 1)
i = _t0
while (c >= 0 && i < _t1) || (c < 0 && i > _t1):
    body
    i = i + _t2
```

This keeps the VM free of iterator machinery until M2's collections land; the lowered step comparison handles both positive and negative steps.

#### Symbol table

A scope stack maps each name to a resolved slot: module scope (globals) or the enclosing function's locals. Rules: a name assigned anywhere in a function body is a local slot for that function; any other name is a global. The pass emits for each `CodeObject` a `names: Vec<String>` table and per-function `local_count`. Two passes overall: pass 1 resolves scopes, pass 2 emits bytecode (matching the "two-pass" row in the pipeline table above).

**P3 implementation (`applepie-symbols`).** `resolve_module(&Module)` consumes the *lowered* AST and returns `Symbols { module, functions }`, where each `ResolvedScope` carries `locals: Vec<String>` (params first, then bindings in first-binding order), `globals: Vec<String>` (first-use order), and `param_count`. `resolve(name)` answers `Access::Local(slot)` or `Access::Global(index)`; a name assigned anywhere in a function (even after a load, Python's classic gotcha) is a local, and nested `def`s being parser-rejected keeps the scope stack to module → function. Because nested defs cannot exist, the module scope has no locals — every module name is a global.

#### Bytecode instruction set

The doc-level `LOAD_NAME`/`STORE_NAME` split, after symbol resolution, into local-slot and global instructions so frames index `Vec` slots instead of string-hashing at runtime:

| Opcode | Operand | Semantics |
|---|---|---|
| `LOAD_CONST` | const index | push `constants[i]` |
| `LOAD_FAST` | local slot | push `frame.locals[slot]` |
| `STORE_FAST` | local slot | pop into `frame.locals[slot]` |
| `LOAD_GLOBAL` | name index | push module global or `NameError` |
| `STORE_GLOBAL` | name index | pop into module global |
| `BINARY_ADD/SUB/MUL/DIV` | — | pop b, pop a, push a∘b; `TypeError` on operand mismatch; `/` yields `Float`, div-by-zero raises |
| `UNARY_NEG` | — | numeric only |
| `COMPARE_OP` | comparison op | ordering only on numbers/strings; `==`/`!=` on any pair; NaN comparisons yield `False` |
| `POP_TOP` | — | discard the top value (statement-level expressions) |
| `UNARY_NOT` | — | boolean negation (M1's `not` is expression-level) |
| `JUMP_IF_TRUE` | target | jump if truthy; needed for `or` short-circuit in `for`-loop lowering |
| `JUMP` | target | unconditional |
| `JUMP_IF_FALSE` | target | pop; jump if falsy |
| `CALL_FUNCTION` | argc | pop argc args then the callee; push new frame; executes `def` bodies or built-ins `print`/`len` |
| `RETURN_VALUE` | — | pop result, pop frame |

Truthiness for jumps: `None`→`False`, `Bool`→itself, numbers→nonzero, `Str`→non-empty. A disassembler is included for golden-output debugging of compiled scripts.

**P4 implementation (`applepie-bytecode` + `applepie-compiler`).** Opcodes carry their operand as a typed payload (e.g. `LoadFast(u8)`, `Compare(CmpOp)`, `Jump(i32)`) instead of a separate arg column; every `Instruction` keeps its source `Span` for runtime `line:col` errors. `compile(&Module)` runs the P3 resolver then emits per-scope `CodeObject`s, returning `Program { module, functions }`. Two implementation decisions deviate from the doc above: (1) `def` statements are **hoisted** — the module bytecode emits nothing for them and `Program.functions` is registered up front, so calling a function before its textual `def` succeeds (M1 deviation, revisited with the module system in M2); (2) internal `BoolOp` nodes compile to short-circuiting jumps that yield a plain boolean, which is sufficient because only the lowered `for`-loop condition consumes them. The emitter also enforces `MAX_EXPR_DEPTH` (1000), failing with `CompileError::ExpressionTooDeep` rather than overflowing the host stack.

#### VM

A single value stack plus a frame stack; `frame { code: CodeObject, ip, locals: Vec<Object> }`. The fetch-decode-execute loop is a `match` over the opcode enum, modeled on RustPython's frame VM.[^17][^3][^21] Frames live on the Rust heap (a `Vec`), so recursion is bounded by memory, not the host stack — but the compiler guards against pathological AST nesting depth to avoid host-stack overflow on deeply nested expressions.

**P5 implementation (`applepie-vm`).** `Vm::new()` seeds the global namespace with the built-ins `print`/`len`; `register_functions(&Program)` then adds the hoisted functions (idempotent), and `run_module(&Program)` executes the module frame. Splitting registration from execution is what lets the P6 REPL keep one persistent VM across commands: globals and functions survive, `run_module` is safe to call repeatedly, and `take_output` drains the print buffer per command. Because functions are not part of `Object` v1, the value stack carries `Value = Object | Function(Rc<CodeObject>) | Builtin`; `def` bodies run by pushing a `Frame` (params in slots 0..param_count, rest `None`) and popping it on `RETURN_VALUE`, which hands the result back to the shared stack. A function stream that exhausts without `RETURN_VALUE` implicitly returns `None`. Jumps may target `instructions.len()` as the virtual end of a stream. The VM enforces `MAX_RECURSION_DEPTH` (1000) with `RecursionError`; on any runtime error the interpreter state (frames + stack) is reset so a later `run_module` starts clean. One display deviation from CPython: floats render Rust-style, so `10.0` prints as `10` (and Rust's `{}` rounds very large floats to ~17 significant digits).

#### Object model v1

```rust
enum Object { Int(i64), Float(f64), Bool(bool), Str(Rc<str>), None_ }
```

Every arithmetic/compare/call opcode `match`es on this enum and raises `TypeError` on mismatch — ApplePie's baseline dynamic type checking with no extra dependency.[^4] This exact enum is a stopgap; M2 replaces it with the slotmap-backed arena heap.

#### Error handling

`Error { kind, span: Span }` where `kind` covers `LexError`, `ParseError`, `NameError`, `TypeError`, `ZeroDivisionError`, `RecursionError`. Spans are captured at lex time and threaded through the AST and bytecode so the CLI can render `line:col: message`. M1 ships no exception machinery — errors terminate the VM with a message and non-zero exit (matching "no exceptions" out-of-scope).

#### Testing strategy

- **Per-crate unit tests:** each crate tests its own contract (token post-pass edge cases, parser golden ASTs, symbol resolution, disassembler output, opcode semantics).
- **Golden script fixtures:** `tests/scripts/*.py` + `.expected` stdout files, run through the CLI; covers the exit-criteria constructs (nested `if`/`while`/`for`, recursion, shadowed locals/globals, truthiness, mixed int/float, div-by-zero).
- **Cross-target verification:** host tests run on the native triple; the other two triples build (compile + link check) as a static library, packaged into an XCFramework for iOS by `scripts/build-staticlib.sh`.[^16][^11] No CI is configured; this runs locally per phase.

**P6 implementation (`applepie-cli`).** The crate is a library plus a thin `[[bin]]` named `applepie`; both consume the same `CliError`-based pipeline. `compile_source` runs lex → parse → for-lowering → compile; `run_source`/`run_program` add the VM and return the captured output; `disassemble_program` renders `== module ==` / `== <fn> ==` sections for `--dis`. Every stage's error carries a `Span`, so `CliError::render(file)` produces `file:line:col: message` and the golden harness compares bare `message()`s. The binary handles `FILE`, `-` (stdin), `--dis FILE`, `-v`/`-h`, and a REPL whose `ParseErrorKind::UnexpectedEof` detection drives the `>>> `/`... ` prompts; the REPL keeps a single persistent `Vm` and drains it with `take_output` per command. Golden fixtures live in `tests/scripts/*.py` paired with `.expected` (exact stdout) or `.error` (exact message) files, walked by `tests/scripts.rs`; the set maps one-to-one onto the M1 exit criteria.

### M1 Execution Plan

| Phase | Deliverable | Acceptance | Status |
|---|---|---|---|
| P0 Scaffold | Cargo workspace, 10 crate skeletons, `applepie-ffi` staticlib + XCFramework | Workspace builds; a dummy `.a` links on all three Apple triples and an XCFramework packages the iOS slices — de-risks the hardest constraint first | ✅ done |
| P1 Lexer | `applepie-token` + `applepie-lexer` (DFA + indent post-pass) | Unit tests incl. blank/comment lines, EOF dedents, CRLF, tab rejection | ✅ done |
| P2 Parser | `applepie-ast` + recursive descent, `for`-loop lowering | Golden AST snapshots for all grammar productions and error cases | ✅ done (29 tests) |
| P3 Symbols | Scope stack + slot resolution | Tests: local shadowing, free names resolve to globals, per-function counts | ✅ done (13 tests) |
| P4 Compiler | Two-pass AST→bytecode + disassembler | Golden disassembly snapshots | ✅ done (14 tests) |
| P5 VM | Stack machine, `Object` v1, built-ins `print`/`len`, runtime errors | Opcode unit tests + recursion guard | ✅ done (28 tests) |
| P6 Integration | Golden script fixtures, CLI, end-to-end harness | Full suite passes on host triple; M1 exit criteria met | ✅ done (8 scripts + harness) |
| P7 Matrix | Three-triple build matrix verified via `scripts/build-staticlib.sh` | All three Apple targets build and link; XCFramework packages the iOS slices | ✅ done |

**Risks & mitigations:**

| Risk | Mitigation |
|---|---|
| iOS device linking surprises | P0 proves a static-lib build on `aarch64-apple-ios` before any interpreter code exists |
| INDENT/DEDENT edge cases | Post-pass unit tests; tabs rejected outright; indentation width tracked in tokens |
| Host-stack overflow on deep ASTs | Parser nesting-depth guard (maps to `RecursionError`), frames on the heap |
| Mixed-type comparison edge cases | Explicit semantics table (NaN→false, cross-type `==` allowed, ordering restricted) |
| `logos` + `no_std` friction | M1 builds with `logos`'s `std` feature; the `no_std`/`talc` allocator work is deliberately deferred to M2[^31] |

## Milestone 2: Data Structures, Functions, Modularity, and Light Static Typing

Builds on M1 with composite data types, first-class functions, basic modularity, and an optional lightweight static type checker — while deferring full OO and any JIT/native-code path (permanently disallowed per the iOS constraint above).

**Scope:**
- Composite types: `list`, `dict`, `tuple`, and core `str` methods (`split`, `join`, `format`, slicing).[^34][^6]
- Heap object model upgrade: arena-of-objects (`slotmap`/`slab`-backed) to support mutable, shared, heap-allocated lists/dicts.
- Garbage collection v1: mark-and-sweep over the object arena and VM roots (stack + frames + globals) — necessary because reference counting alone risks cycles once lists/dicts nest and mutate, the same reasoning behind MicroPython's real GC rather than pure refcounting.[^4]
- First-class functions and closures: functions as values, captured upvalues for nested `def`.
- Exception handling: `try`/`except`/`finally` with VM-level unwinding, conceptually modeled on RustPython's exception-state stack.[^5]
- Minimal module system: single-file "modules" resolved from an in-memory registry (no filesystem import machinery yet).[^34]
- Bytecode serialization (stretch goal): a binary bytecode cache format, analogous to MicroPython's `.mpy` frozen bytecode, avoiding re-parsing on every app launch — directly relevant to the iOS embedding use case.[^17][^34]

### Light Static Type Checker (Python 3.14-informed)

A single-pass, non-incremental static checker runs as an optional compiler stage between the symbol-table pass and bytecode emission — no Salsa or IDE-scale incremental infrastructure, since that is overkill for an embedded runtime and would be a multi-month sub-project on its own. Scope, informed by current Python 3.14 typing semantics:[^35][^36][^37]

- **Deferred annotation resolution (PEP 649-aligned):** as of Python 3.14, annotations are no longer eagerly evaluated at definition time — they resolve lazily via a hidden `__annotate__`-style mechanism, which is why forward references like `class Node: next: Node` now work without quoting. ApplePie's checker should likewise defer resolving annotation expressions until after a full symbol-table pass, rather than requiring eager, definition-order-sensitive resolution.[^38][^39][^40]
- **Unified union representation:** `Union[int, str]` and `int | str` produce the same underlying type as of 3.14 (though no longer reliably cached/interned, so identity comparisons should not be relied upon)[^38]. The checker needs only one internal union representation regardless of source syntax.
- **PEP 695 generic syntax:** support the modern `def f[T](x: T) -> T` / `class Box[T]:` inline type-parameter syntax and `type X = ...` lazy alias statements as the idiomatic generics form, rather than legacy `TypeVar`-based generics.[^41]
- **Out of scope:** full bidirectional type inference, incremental caching, whole-program cross-module analysis, and non-typing 3.14 features such as template strings (PEP 750) or subinterpreters (PEP 734), which are runtime/stdlib concerns unrelated to the type system.[^42][^43]

**Explicitly out of scope for M2:** classes/inheritance, generators/coroutines, async, full CPython-compatible stdlib, any native/JIT code generation (permanently excluded per the iOS constraint), multi-threading.[^29]

**Exit criteria:** scripts using lists/dicts, closures, try/except, and multi-module composition execute correctly on all three Apple target triples; a GC stress test (many short-lived nested lists) shows no unbounded memory growth; the optional type checker correctly flags a test suite of annotated scripts including forward references, unions, and PEP 695 generics; benchmark scripts are compared against MicroPython's published constrained-device numbers as a VM-overhead sanity check.[^6]

### M2 Implementation Status (M2.md phased plan)

M2 is being delivered through a phased plan documented in `M2.md`. **Phases 1–3 are complete** on the host triple (the lists/dicts/closures/try-except/modules/type-checker scope above remains deferred — see `STATIC_ANALYSER.md` for the checker and `HEAP_GC.md` for the full composite-object GC design):

- **Static analysis (`applepie-analyser`).** A new crate replaces `applepie-symbols`: it produces `Symbols` (scope/access resolution) plus `E1001`/`E1002`/`E1003` diagnostics carrying message + span. `compile(&Module, &Symbols)` no longer resolves names itself; the CLI gates compilation on empty diagnostics, so invalid-name programs are rejected before code generation (non-zero exit, no bytecode, no VM run) and every diagnostic renders as `file:line:col: error[Exxxx]: ...`. The REPL feeds the VM's `global_names()` back to the analyser as predeclared bindings so cross-command state resolves. Module-level loads are order-sensitive; function locals are pre-scanned whole-body; `E1003` is deliberately flow-insensitive. See `STATIC_ANALYSER.md` for the deferred flow-sensitive and full type-checking work.
- **Expression surface.** `and`/`or`/`not` with Python precedence, conditional expressions (`a if cond else b`), and value-yielding short-circuit `and`/`or`. **Jump semantics change from M1:** `JUMP_IF_FALSE`/`JUMP_IF_TRUE` are now *non-popping* (peek the top of stack), and the compiler balances every condition with an explicit `POP_TOP` on each path — this is what makes operand-yielding `and`/`or` and conditional expressions possible without popping. All conditions are jump targets that read the top without consuming it. The M1 text above (pop-based conditional jumps) is superseded by this.
- **Heap object model + GC (`applepie-vm`).** `Object` v1 is absorbed into a single `Value` enum; heap-backed values are `Value::Obj(GcRef)` with opaque `GcRef(u32)` handles into a VM-owned `Heap` arena (strings are the first `Object` kind). A stop-the-world mark-and-sweep collector roots the operand stack, every frame's `locals`, and the `globals` map, runs at string-allocation safe points (`LOAD_CONST` of a string, string `+`), and derives its next threshold from surviving allocation size (~2×, with a floor). Strings allocate on load; `len`, `print`, `+`, comparisons, and truthiness resolve through the heap. There is no `Display` for `Value` that bypasses the heap; error messages preserve the M1 spelling (`Int(1)`, `Str("x")`). No weak references, finalizers, or concurrency. See `HEAP_GC.md` for the deferred composite-object/lambda design.

## Design Trade-offs Worth Flagging for Reviewers

Four decisions deviate from the reference systems and merit an explicit "Alternatives Considered" callout: choosing a hand-rolled parser over `ruff_python_parser`/`ruff_python_ast` for size and versioning reasons despite giving up free CPython-grammar fidelity; choosing a safe arena/slotmap object model over MicroPython's unsafe tagged-pointer scheme for development velocity at some memory-density cost; choosing mark-and-sweep GC already at M2 rather than deferring it, since heap-mutable lists/dicts make refcounting-only unsafe against cycles almost immediately; and choosing a non-incremental, non-Salsa type checker over `ty`'s architecture, trading IDE-grade responsiveness for a dramatically smaller implementation appropriate to an embedded runtime rather than a language server.[^36][^23][^24][^35][^4]

---

## References

1. [Secure Scripting with CHERIoT MicroPython](https://www.dcs.gla.ac.uk/~jsinger/pdfs/cc25.pdf)

2. [RustPython-intro/README.md at master · ruwanego/RustPython-intro](https://github.com/ruwanego/RustPython-intro/blob/master/README.md) - Introduction to RustPython [WIP]. Contribute to ruwanego/RustPython-intro development by creating an...

3. [RustPython/architecture/architecture.md at main](https://github.com/RustPython/RustPython/blob/main/architecture/architecture.md) - This document contains a high-level architectural overview of RustPython, thus it's very well-suited...

4. [MicroPython: REPLs everywhere](https://www.min2rien.fr/wp-content/uploads/2015/09/MicroPython-Inria-2nd-September-2015.pdf)

5. [RustPython/RustPython | DeepWiki](https://deepwiki.com/RustPython/RustPython/1-overview) - This page provides a high-level introduction to RustPython, a Python-3 interpreter written entirely ...

6. [MicroPython - Open Source Embedded Library](https://osrtos.com/library/micropython/) - MicroPython is a lean and efficient implementation of the Python 3 programming language specifically...

7. [Is JavaScriptCore framework on iOS 7 using JIT compilation?](https://stackoverflow.com/questions/22281265/is-javascriptcore-framework-on-ios-7-using-jit-compilation) - Based on some googling it seems like JavaScript on ios is JIT compiled sometimes and sometimes not. ...

8. [is it prohibited using of JIT(just-in-time) compiled code in ...](https://stackoverflow.com/questions/5054732/is-it-prohibited-using-of-jitjust-in-time-compiled-code-in-ios-app-for-appstor) - I heard that JIT compiled code is not allowed in iOS AppStore because placing executable code in hea...

9. [Difference between Dart interpreter and Dart JIT compiler?](https://stackoverflow.com/questions/69249794/difference-between-dart-interpreter-and-dart-jit-compiler/69407324) - Background In AOT compiling Dart for iOS Android (Dart Developer Summit 2016): iOS restriction: Can'...

10. [Is JIT compiling on iOS possible with iOS entitlement "com. ...](https://github.com/LuaJIT/LuaJIT/issues/1072) - You can't use this entitlement on iOS. So the short answer is no. There is currently no way on iOS t...

11. [objc2::topics::cross_compiling - Rust](https://docs.rs/objc2/latest/objc2/topics/cross_compiling/index.html) - Cross-compiling from Linux/Windows

12. [*-apple-ios - The rustc book - Rust Documentation](https://doc.rust-lang.org/rustc/platform-support/apple-ios.html)

13. [Cross-compiling a library (written in rust) inside linux to target ios ...](https://users.rust-lang.org/t/cross-compiling-a-library-written-in-rust-inside-linux-to-target-ios-devices/37593) - Has anyone tried to cross compile libraries (written in rust) inside Linux to target ios devices? Wh...

14. [The rustc book](https://dev-doc.rust-lang.org/beta/rustc/platform-support/aarch64-apple-ios-sim.html)

15. [[Tutorial] How to cross compile for iOS from Linux in RUST](https://www.reddit.com/r/jailbreakdevelopers/comments/lhhtdj/tutorial_how_to_cross_compile_for_ios_from_linux/)

16. [Building and Deploying a Rust library on iOS](https://mozilla.github.io/firefox-browser-architecture/experiments/2017-09-06-rust-on-ios.html)

17. [the joy of building a bytecode VM from scratch - viveknathani](https://vivekn.dev/blog/bytecode-vm-scratch/) - viveknathani - blog

18. [logos - Rust](https://docs.rs/logos/latest/logos/) - Lexer is the main struct of the crate that allows you to read through a Source and produce tokens fo...

19. [Beating the fastest lexer generator in Rust](https://alic.dev/blog/fast-lexing) - This blog post takes a look at a popular Rust crate for generating lexers, a crate for writing effic...

20. [Parsing - Rust Project Primer](https://rustprojectprimer.com/ecosystem/parsing.html) - In general, if you want to parse binary data, the nom crate seems to be the most popular. For parsin...

21. [RustPython：用Rust重构Python的工程实践与深度探索](https://www.nowcoder.com/discuss/825762407870971904) - 在Python生态中，CPython的统治地位长期未被撼动。但当我第一次在GitHub上看到RustPython这个项目时，其20.8k的Star数和"完全用Rust实现Python 3"的宣言立即吸...

22. [ruff_python_ast - Rust Package Registry](https://crates.io/crates/ruff_python_ast/range/%5E0.0.3) - This is an internal component crate of Ruff. Dependencies Dependents. K SLoC Size: 138 KiB Package. ...

23. [rustpython-ruff_python_parser - parser](https://lib.rs/crates/rustpython-ruff_python_parser) - #198 in Asynchronous. 31,324 downloads per month. Used in 26 crates (8 directly). MIT license. 2MB 4...

24. [Publishing Internal Crates to crates.io · Issue #10417](https://github.com/astral-sh/ruff/issues/10417) - Ruff really has the best rust python parser around. Ruff's crates on crates.io? Can you use git depe...

25. [rustpython-ruff_python_ast - crates.io: Rust Package Registry](https://crates.io/crates/rustpython-ruff_python_ast) - rustpython-ruff_python_ast v0.15.8. Unofficial fork for RustPython. Readme · Code · 1 Version · Depe...

26. [ruff_python_ast/generated.rs](https://docs.rs/ruff_python_ast/latest/src/ruff_python_ast/generated.rs.html) - Source of the Rust file `src/generated.rs`.

27. [littrs-ruff-python-parser](https://lib.rs/crates/littrs-ruff-python-parser) - This crate can be used to parse Python source code into an Abstract Syntax Tree. The functionality o...

28. [Register-based virtual machine? · Issue #2790 · micropython/micropython](https://github.com/micropython/micropython/issues/2790) - Has anybody thought about adding a register-based bytecode to MicroPython, either as a configuration...

29. [wren/doc/site/qa.markdown at main · wren-lang/wren](https://github.com/wren-lang/wren/blob/main/doc/site/qa.markdown) - The Wren Programming Language. Wren is a small, fast, class-based concurrent scripting language. - w...

30. [r/rust - Logos - Create ridiculously fast Lexers](https://www.reddit.com/r/rust/comments/9z87z7/logos_create_ridiculously_fast_lexers/) - Here is a crate I wrote that allows you to quickly make a Lexer that reads source code at ~1GB/s on ...

31. [SFBdragon/talc: A fast and flexible allocator for no_std and ...](https://github.com/SFBdragon/talc) - A fast and flexible allocator for no_std and WebAssembly - SFBdragon/talc

32. [Battle of the parsers: PEG vs combinators](https://www.synacktiv.com/en/publications/battle-of-the-parsers-peg-vs-combinators) - Comparing with Pest. Overall using Nom to write our parser resulted in much less code than with Pest...

33. [Cross-Compilation | PyO3/pyo3 | DeepWiki](https://deepwiki.com/PyO3/pyo3/5.6-cross-compilation) - This page documents PyO3's cross-compilation system, which enables building Python extensions for a ...

34. [MicroPython on microcontrollers¶](http://docs.micropython.org/en/latest/reference/constrained.html)

35. [ty: Astral's New Type Checker (Formerly Red-Knot)](https://talkpython.fm/episodes/show/506/ty-astrals-new-type-checker-formerly-red-knot) - Incremental analysis with Salsa Ty uses the Salsa crate to cache and recompute only what changes, cr...

36. [ty: What Incremental Type Checking Actually Means in ...](https://aniketkarneai.com/blog/2026-05-21-ty-incremental-type-checking-10x-faster) - Salsa is a framework for incremental computation — it tracks which inputs affect which outputs, and ...

37. [Salsa - dcreager.net](https://dcreager.net/languages/rust/salsa/)

38. [What's new in Python 3.14 — Python 3.14.7 documentation](https://docs.python.org/3/whatsnew/3.14.html) - The biggest changes include template string literals, deferred evaluation of annotations, and suppor...

39. [PEP 649 – Deferred Evaluation Of Annotations Using ...](https://peps.python.org/pep-0649/) - Annotations are a Python technology that allows expressing type information and other metadata about...

40. [Python 3.14 Deferred Annotations: The TYPE_CHECKING Trap ...](https://krun.pro/python-314-deferred-annotations/) - How PEP 649’s deferred annotations in Python 3.14 turn safe TYPE_CHECKING imports into runtime NameE...

41. [Generics & Type Aliases (PEP 695) - Python Architecture](https://www.stanza.dev/courses/python-architecture/modern-type-system/python-architecture-generics-type-aliases) - Generics let you write functions and classes that work with any type while preserving type safety, a...

42. [Python 3.14 Released and Other Python News for ...](https://realpython.com/python-news-november-2025/) - Python 3.15.0a1 includes PEP 686, which will make UTF-8 the default character encoding for open file...

43. [Python 3.14 Has Arrived: A Deep Dive into the New Features](https://dev.to/mechcloud_academy/python-314-has-arrived-a-deep-dive-into-the-new-features-56pn) - In a significant change for type hinting, Python 3.14 now enables deferred evaluation of annotations...

