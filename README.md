# ApplePie

ApplePie is a static checker and interpreter for a restricted, strictly typed
subset of Python 3.15. The Rust workspace includes a CLI, a language server,
a VS Code extension, and a Swift embedding example for iOS.

`applepie run FILE`
checks and compiles the entry and its reachable project imports before running
any user code. It uses the nearest `applepie.toml` when present, and
`applepie run --manifest PATH FILE` selects one explicitly. Runtime capability
limits and the remaining convergence work are tracked in [M49](M49.md).
`applepie FILE` also runs checked code. With no arguments, or with
`applepie repl`, it starts a checked interactive session. End an indented
suite with a blank line. The legacy runtime remains available through its
Rust APIs.

## Architecture and iOS requirement

All static-analysis and LSP library functionality must build for iOS. Only
the outer desktop adapters, such as executable entry points, standard input
and output, process exit handling, and the VS Code client, are outside this
requirement. New features and dependencies must preserve this boundary.

| Component | Role | iOS build requirement |
|---|---|---|
| `applepie-token`, `applepie-lexer` | Shared lexical frontend | Required |
| `applepie-checker` | Parser, AST, subset validation, resolution, type and flow analysis, project interfaces | Required, including project/filesystem APIs |
| `applepie-ast`, `applepie-analyser` | Runtime analyser and its AST | Required |
| `applepie-lsp` library | Document state, diagnostics, hover, JSON-RPC and stream framing | Required |
| `applepie-bytecode`, `applepie-compiler`, `applepie-vm`, `applepie-cli` library | Checked compilation and execution, including retained output on errors | Required |
| `applepie-lsp` binary, CLI binary, VS Code client | Desktop process and editor integration | Desktop adapters |

An embedded Rust host can use `applepie_checker::analyze` directly or keep an
`applepie_lsp::server::Server` and call `handle_message` for each decoded LSP
message. The result contains an optional outgoing message and a session-exit
signal. The library never exits the app or writes to process standard streams.
`Server::run` also supports host-supplied framed readers and writers and
returns transport/decoding errors to the caller.

Analysis is synchronous; the host chooses its execution thread. Project APIs
use ordinary filesystem paths, so an iOS host must supply files accessible to
the app. Source-only analysis and standalone open-document LSP diagnostics do
not require an on-disk project. Rust `std` is permitted; `no_std` is not a
requirement for this analyser/LSP profile.

## Build and verify

Use Rust 1.90 or newer for the workspace. Try `cargo run --locked -p applepie-cli`
to start the interactive session. The script example below runs as a file with
the same CLI.

To try the current analyser in an editor, install Rust, Node.js/npm, `just`,
and VS Code (1.82 or newer), then run:

```sh
just dev
```

This builds the current LSP, installs the locked VS Code client dependencies,
and opens an Extension Development Host with the repository and
`editors/vscode/demo.applepy` loaded. Other installed extensions are disabled
in this window so they don't interfere with the demo. Hover names to see
types; change an annotation to an incompatible type to see live diagnostics in the editor
and Problems panel. The ApplePie output channel contains server logs.
If VS Code asks, trust this checkout to enable the local extension.

The launcher finds `code` on PATH or the standard macOS VS Code application.
Set `APPLEPIE_CODE` to a compatible editor CLI path to override it. After
changing the Rust server, close the development window and rerun `just dev`
to rebuild and start the updated server. The first launch needs network access
to install dependencies. ApplePie currently activates for `.applepy`, `.applpy`,
and `.applepie.py` files.

Run the host checks with `just check`.

The checked interpreter supports annotations, ordinary functions and lambdas,
positional and keyword arguments, definition-time defaults, list methods and
slices, and loops over lists, tuples, Unicode strings, and dictionary keys.
For example:

```python
def add(x: int, y: int) -> int:
    return x + y

answer: int = add(2, 3)
print(answer)
```

Save this as `example.py` and run `cargo run -p applepie-cli -- run example.py`.

For the executable language gate, run `just spec-check` with exact CPython
3.15.0. Set `APPLEPIE_PY315` to the path of a 3.15.0 interpreter
when `python3.15` is not on `PATH`; the gate rejects other patch or prerelease
versions.
`just runtime-check` runs only the controlled execution comparison. The same
corpus is included in `just check` as a Rust regression test; that host test
does not substitute for the exact Python oracle.

The per-case interpreter suite lives under `spec/runtime/`. Run
`just functional-check-host` for local checked execution, `just functional-check`
for host and iOS Simulator parity, and `just functional-coverage` for the
M61–M64 evidence matrix. `just functional-check-all` remains red until every
required variant has a passing case on both targets.

On macOS with Xcode and its iOS SDKs,
install the target standard libraries once:

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios
```

Then run:

```sh
just ios-build    # Release library builds: device, arm64 simulator, x86_64 simulator
just check-apple  # Host checks, iOS library builds, and simulator functional tests
```

The iOS gate builds the analyser, LSP, checked compiler, VM, and CLI libraries with
the lockfile, without disabling features to obtain an iOS build. It excludes
desktop binary targets. `ios-build` is a library cross-build only;
`check-apple` additionally executes the functional test app on iOS Simulator.
For Swift applications, `just staticlib` builds
`target/applepie-universal/ApplePie.xcframework`. It exposes the checked
runtime as the `ApplePie` module for iOS devices and simulators.
`just swift-check` links the packaged library into a Swift test app and runs
it on iOS Simulator. See the [Swift embedding example](examples/swift-embedding/README.md)
for the API and build commands.

## Current and proposed milestones

[M49](M49.md) records completed checked interpreter convergence for host and
iOS Simulator on 2026-12-04: checked CLI/REPL dispatch, project imports,
defining-module state, and frozen source execution. M50–M60 supplied the named
single-file slices; M61–M64 supplied the portable functional catalogue and
closed the original 33 documented semantic gaps. The M49 release report records
167 cases passing on each target, parity, and no missing required variants.
The compile gate covers all 188 current checker pass fixtures; runtime claims
use bounded programs and exact CPython 3.15.0 comparisons.

[M65](M65.md) packages checked execution for Swift/C hosts. The next sequence
is [M66](M66.md) (capability and semantic evidence audit), [M67](M67.md)
(audited single-file closure), [M68](M68.md) (portable project functional
coverage), and [M69](M69.md) (embedding controls and structured results).
M66 is complete as an audit milestone: the compile-only scanner, validated
evidence registry, audit commands, fresh host/simulator/oracle evidence, and
release gates pass. Its four newly reproduced semantic differences are owned by
M67. The registry distinguishes 19 defensive guards, two capability gaps, one
resource boundary, one project-input context, and five reachability reviews. The detailed
plans and dependencies are in the
[interpreter follow-up plan](INTERPRETER_CONVERGENCE_PLAN.md).

M40–M46 and M48 have complete host
implementations; their milestone-specific release gates retain their
requirements. M41 has profile propagation, exact
checker/LSP source ranges, a seventy-rule executable catalogue, and a
complete documentation-example audit. Its 70-rule catalogue maps every
language chapter to validated rule IDs and exact evidence, and its expanded
231-source slice passed the original Python 3.14.7 and 3.15.0rc3 gate. Its pinned typing audit uses validated evidence-case IDs
rather than raw paths.
M42 now also has explicit controlled-analysis outcomes, source/project
admission limits, versioned LSP document records, unchanged-document analysis
reuse, immutable configured-project snapshots, exact configured-result reuse,
dependency republishing, and a deterministic robustness gate; recursive
value-flow/alias relation and recursive substitution budgeting are shared
across project modules. It also exposes `Send`-safe owned analysis jobs with
immutable inputs, cooperative supersession, and generation-checked completion,
so stale edit/dependency/profile/close-reopen results are discarded. Its
portable action state machine supports pending/cancelled hover requests, and
the desktop binary now uses a dedicated reader plus one bounded, coalescing
analysis worker, with watched-file notifications conservatively recapturing
open projects. Exact configured snapshots/results are shared across open files
and counted once against a 16 MiB conservative retained-capacity budget that
includes source buffers, diagnostics, type/flow data, and project metadata.
Recursive rendering, union normalization, generic unification, type-variable
scans, protocol-`Self` rewriting, and inherited class-surface copying share the
analysis work control. Validation, import resolution, flow walks, annotation
qualifier scans, and project graph/interface traversal now use the same shared
budget. The host quality, robustness, fuzz, reference, and conformance-report
gates pass, as do all 231 specification cases under Python 3.14.7 and
3.15.0rc3; the required iOS SDK remains unavailable on this host. A separate host-only bounded
fuzz smoke tool covers source analysis, project
graphs, and LSP framing, and `M42_PERFORMANCE.md` records the in-process
latency, cancellation-distance, and peak-memory baseline. M43's host
implementation is complete: its reference gate includes controlled behavior,
negative edits, validated quick starts/backlog decisions, performance notes,
and a real multi-project unsaved-dependency LSP scenario with embedded/framed
parity, cancellation, and reordered-completion coverage. Its reference graphs
pass both analyser profiles; only iOS release validation remains unavailable
on this host. M44 now has its host-side functional checker contract in place:
138 active cases, no expected failures, generated case documentation, and
typed `list.append` and `list.extend`. M45 audits the acceptance obligations
against executable evidence. M46 adds a concrete type inventory after
monomorphisation and rejects unresolved or unbounded specializations before a
clean source or project result. M47 pins stable CPython 3.15.0 and passes the
full dual-interpreter specification gate with 241 source cases per version.
M48 makes Python 3.15 the sole supported source profile. It removes the 3.14
option from source and project analysis, CLI checks, LSP sessions, rule
evidence, and reference manifests. The exact 3.15.0 single-profile gate
passes. The later M49 release record includes full Xcode validation and required iOS
builds and simulator execution.

| Milestone | Intended outcome |
|---|---|
| [M40: Acceptance contract and soundness repair](M40.md) | Define the guarantee and repair unsafe guards, aliased mutation, and parser depth handling. |
| [M41: Versioned executable language specification](M41.md) | Link language rules to precise evidence and mandatory Python 3.14/3.15 validation. |
| [M42: Bounded analysis and reliable embedded LSP](M42.md) | Add work limits, cancellation, consistent analysis snapshots, and robustness coverage. |
| [M43: Reference libraries and strict subset usability](M43.md) | Demonstrate useful checked libraries and admit at most two evidence-backed feature additions. |
| [M44: Functional-first language evolution](M44.md) | Make source-level functional cases, including strict expected failures, the starting point for subsequent language work. |
| [M45: Checker soundness audit](M45.md) | Audit the accepted language against each static acceptance obligation. |
| [M46: Concrete types after monomorphisation](M46.md) | Produce concrete variable and function-instance types and admit typed `list.extend`. |
| [M47: Stable Python 3.15 gate](M47.md) | Validate the admitted subset with the final CPython 3.15.0 release. |
| [M48: Python 3.15-only support](M48.md) | Make 3.15 the sole source profile and reject 3.14 configuration. |
| [M49: Checked interpreter convergence](M49.md) | Run a first typed source slice through the checker and interpreter, then close the remaining execution gaps. |
| [M50: Checked execution contract and compiler boundary](M50.md) | Measure the first runtime slice against Python 3.15 and compile the checker AST directly. |
| [M51: Ordinary checked functions and calls](M51.md) | Add callable values, parameter kinds, keywords, and definition-time defaults. |
| [M52: Checked list operations and slices](M52.md) | Execute typed list methods, slice reads, and in-place list extension. |
| [M53: Checked iteration and loop control](M53.md) | Add finite builtin iteration, loop exits, and loop `else`. |
| [M54: Checked list and dictionary comprehensions](M54.md) | Execute the admitted finite comprehension clauses with isolated scope. |
| [M55: Checked sets and set comprehensions](M55.md) | Add set values, operations, iteration, and set comprehensions. |
| [M56: Finite checked expressions and assignments](M56.md) | Execute the remaining finite scalar syntax over existing values. |
| [M57: Finite positional expansion and variadic parameters](M57.md) | Add fixed tuple call expansion and variadic captures. |
| [M58: Ordinary checked class objects](M58.md) | Add class objects, instances, fields, methods, and constructors. |
| [M59: Checked records and special class families](M59.md) | Execute admitted dataclass, NamedTuple, TypedDict, enum, and protocol surfaces. |
| [M60: Checked exceptions and context managers](M60.md) | Add catchable exceptions, unwinding, and context cleanup. |
| [M61: Functional test pipeline and core semantics](M61.md) | Design and validate each case's analysis-to-output pipeline; migrate the corpus and cover core values/expressions. |
| [M62: Functions, collections, and control-flow functional coverage](M62.md) | Verify calls, scopes, mutation, iteration, and comprehensions with observable results. |
| [M63: Object and record functional coverage](M63.md) | Verify ordinary classes and each admitted synthesized record behavior. |
| [M64: Cleanup, recovery, and composed interpreter programs](M64.md) | Verify exceptions, cleanup, recovery, and workflows; audit cumulative coverage. |
| [M65: Swift embedding](M65.md) | Package checked execution for Swift apps and exercise the public C interface on iOS Simulator. |
| [M66: Interpreter capability and semantic evidence audit](M66.md) | Inventory compiler acceptance, observable behavior, boundaries, and owned findings. |
| [M67: Audited single-file semantic closure](M67.md) | Resolve audited semantic differences and verify interactions on both targets. |
| [M68: Portable checked-project functional coverage](M68.md) | Run registered project fixtures and snapshot/error variants on host and simulator. |
| [M69: Checked embedding controls and structured results](M69.md) | Add structured diagnostics, caller budgets, cancellation, and ABI compatibility evidence. |

The checker sequence is M40 → M41 → M42 → M43 → M44 → M45 → M46 → M47 → M48. Host-side work
on M40–M46 preceded the iOS validation. Those milestones and M48
preserve analyser/LSP functionality in the iOS library builds and use
`just check-apple` as a completion gate. M47 closes the stable Python 3.15
gate independently; `just release-check` still requires iOS builds. Later
milestones retain the specification and robustness gates introduced by
earlier ones. Upstream conformance gaps inform feature
selection but do not override soundness requirements or deliberate exclusions.
M66 refreshes the distinction between compile acceptance and verified runtime
behavior, with owned findings and explicit target evidence.

## Language documentation

- [Acceptance contract and interface assumptions](ACCEPTANCE.md): result semantics and the current M40 boundary.
- [Static analyser specification](STATIC_ANALYSER.md): current language rules.
- [Typing profile and conformance](TYPING_SPEC.md): supported and excluded
  typing behavior, pinned upstream evidence, and the audited feature gaps.
- `M8.md` through `M39.md`: checker milestone plans and completion records.
- [Original runtime design](DESIGN_DOC.md): historical M1/M2 architecture.

## License

ApplePie is available under the [MIT License](LICENSE). See the
[conformance notice](conformance/NOTICE) for the upstream typing examples
referenced by the test fixtures.
