# Interpreter functional test plan: M61–M64

<!-- functional-requirements: P01 P02 P03 P04 V01 V02 V03 V04 E01 E02 E03 E04 E05 F01 F02 F03 F04 F05 F06 C01 C02 C03 C04 C05 C06 C07 L01 L02 Q01 Q02 O01 O02 O03 O04 O05 R01 R02 R03 R04 R05 R06 R07 R08 X01 X02 X03 X04 X05 X06 X07 X08 X09 S01 S02 S03 S04 -->

> **Status: M61–M64 complete, including semantic gap closure (2026-10-24).**
> All 163 cases are active. Host and iOS Simulator execution agree; all 56
> requirement rows have coverage, with zero missing variants and zero known
> semantic gaps. Exact CPython 3.15.0 oracle comparison and the inherited
> release gate passed.

The original test-delivery closure preserved 33 known semantic gaps in a
155-case corpus. All 33 are now implemented and promoted to active cases.
Eight additional regressions cover escaped representations, dynamic call
expansion, transitive scope declarations, dataclass option contracts,
initialization order, hash failures, frozen writes, and dataclass inheritance
preflight rejection. The original 49 migrated source files retain their hashes
and historical runtime goldens. Two former dataclass capability controls now
execute successfully; their historical rejection records remain in the
migration map and their new output is verified by the Python oracle.

Closure evidence:

- `just release-check` passed with
  `APPLEPIE_PY315=/opt/homebrew/opt/python@3.15/bin/python3.15` and
  `DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer`.
- `target/functional/e75eb401fbc14907a69896634aab8a7e.json` records 163 PASS
  results on each target, matching parity, and no missing coverage.
- The final `just check ios-build functional-check-all --json
  target/functional/m64-semantic-closure.json` run also includes builtin GC
  safe points and factory failure/recovery supplements. The strict report
  records every case's desired outcome, target observations, and supplements.
  Run `0499d280e7a94eb2bcb595efba3390ab` has 326 PASS results, parity true,
  and no missing coverage. All factory GC/recovery supplements pass on both
  platforms.

The closed scope is the declared single-file interpreter contract through
M64. Capability rejection controls remain passing tests of an intentional
boundary; they are not known semantic gaps. Project imports, arbitrary
reflection, and broader Python compatibility remain separate work.

The primary test is a small, typed Python program: pass type checking and
static analysis, run that same admitted program in the interpreter, and
compare its observable result with a reviewed expectation. The suite should
make it easy to see which behavior failed, reproduce one case, and identify
missing interpreter coverage.

## Starting point and scope

The migration baseline had 49 programs in `spec/runtime/`, with expectations
in the `[[runtime]]` entries of `spec/evidence.toml`. They now live in per-case
directories; `spec/runtime/migration.json` records their old paths, source
hashes, and expectations. `tools/applepie-functional/tests/catalogue.rs` is
the host workspace gate. `just runtime-check` compares desired outcomes with
exact CPython 3.15.0 through `scripts/spec-check.py` when that interpreter is
available. The baseline includes admission and capability controls.

The current checked frontend combines type, name-resolution, subset, and flow
analysis in `applepie_checker::analyze_for_execution`. Its `execution_input()`
then supplies the binding plan and concrete type inventory to the compiler.
The separate legacy `applepie-analyser` runs on a different, smaller AST and
is not part of checked execution.

**Agreed interpretation of “type checker and static analyser”:** require the
complete checked frontend analysis and execution-input validation before VM
entry. Report those stages explicitly without inventing two independent
checker executables or reparsing through the legacy language.

**Required execution platforms: macOS host and iOS Simulator.** Both run the
complete portable corpus, including analysis and binding validation on the
target itself. Cross-compilation alone does not satisfy this requirement.
These are test-delivery milestones: precisely recorded semantic gaps may
remain at completion, but missing tests or missing platform execution may not.

These milestones cover the admitted single-file surface through M60 and its
interactions. They add functional evidence, not new language semantics.
Failures may require fixes in the implementation milestone that owns them.
Project imports, async/generators, arbitrary standard-library execution, and
reflection stay outside this test contract until separately admitted.

## Required pipeline

1. **Load:** read one immutable UTF-8 source snapshot and validate its case
   metadata. A missing file or malformed expectation is a harness failure.
2. **Check and analyse:** run `analyze_for_execution` to completion. Successful
   runtime cases require no diagnostics; cancellation or resource exhaustion
   is not successful analysis.
3. **Validate execution input:** obtain the retained AST, binding plan, types,
   and concrete specializations through `execution_input()`. A failure stops
   the case before compilation or VM execution.
4. **Compile and preflight:** compile that exact input. Capability preflight
   must traverse unreachable and nested code before a runnable program is
   returned. A runtime case cannot pass with an unsupported result.
5. **Execute:** start a fresh VM, retain partial stdout, and capture the
   structured success or exception outcome. No execution occurs after an
   earlier-stage failure.
6. **Compare:** compare stdout exactly with the checked-in golden file. Check
   the declared runtime outcome and, for failures, structured exception class
   and source location. Selected cases also check cause chains and messages.

The runner should use the production checked path, sharing its preparation
code if stage reporting needs a small API extraction. It must not implement a
second checker/compiler pipeline merely for tests. Normal cases analyse once
and execute the retained result. A small CLI contract suite checks that
`applepie run` has the same admission, output, error, and exit-status behavior.

Every report identifies the case ID and first failing stage: metadata,
analysis, execution-input, capability, runtime, comparison, or oracle. A panic,
crash, timeout, or output overflow is never an expected language exception.

## Host and simulator execution contract

### Shared worker and target adapters

The repository currently has iOS library build scripts, not a simulator
execution runner. Implement that runner in M61 before adding the bulk corpus.
Extract portable case execution and structured observation into a test-support
library used by both adapters. It calls the shared production checked path;
neither adapter implements its own analysis/compiler pipeline.

- The host adapter starts one fresh worker subprocess per case.
- The simulator adapter uses a minimal native iOS test app linked to a Rust
  static library exposing a test-only entry point. Keep this bridge separate
  from the existing public embedding ABI. The app processes one request and
  writes one result; the macOS controller launches a fresh process per case.
- Stage immutable source requests in the app's data container using its path
  returned by `simctl get_app_container`. Write requests before launch; write
  results atomically. Give each request a unique run ID and case ID and reject
  missing, stale, truncated, duplicate, or mismatched results.
- The shared worker runs analysis, execution-input validation, compilation,
  and execution on the target. Do not send host-compiled bytecode to the app.
- The macOS controller compares both observations against the same metadata
  and goldens. Do not fork sources, goldens, or language expectations by target.
  Stage/outcome, stdout, diagnostics, and selected exception fields must also
  agree between targets; omit timing and environment metadata from parity.
- Keep CLI argument/exit-status checks and controller self-tests on the host.
  Portable VM recovery and forced-GC supplements must run on both targets;
  factor their execution bodies into test support rather than relying solely
  on host `cargo test` registration.

Use the host-native simulator architecture: `aarch64-apple-ios-sim` on Apple
Silicon or `x86_64-apple-ios` on Intel. One iOS simulator runtime is required per
run; physical-device execution and a multi-runtime simulator matrix are outside
these milestones. Existing library cross-build requirements remain intact.

### Simulator lifecycle and prerequisites

Use `scripts/functional.py` as the host controller, with build/app
support under `tools/applepie-functional/`. Require macOS, selected full Xcode,
the simulator SDK, the Rust target, and an installed available iOS runtime.
Report missing prerequisites as infrastructure failures, never successful skips.

Accept `APPLEPIE_SIMULATOR_UDID` to use a specific available iOS simulator.
Otherwise create a temporary simulator using the newest available iOS runtime
and the lexicographically first compatible iPhone device type. Log the chosen
runtime identifier/version, device type, UDID, Rust target, Xcode version, and
case inventory digest. Boot and await readiness before timed case execution.
Build/install the app once per invocation and copy the selected immutable
requests once; build and boot time are outside per-case limits.

Use an isolated app bundle identifier and run directory. On completion or
interruption, terminate the test app and remove only this run's files/app.
Shut down and delete only a simulator created by this controller. Leave a
user-supplied simulator's prior boot state intact. Preserve failed-run reports
under `target/functional/` and print their location. No network is needed after
toolchain/runtime prerequisites are installed.

### Limits and structured results

Add optional bounded execution with 10,000,000 executed instructions and 64 KiB
of buffered stdout per case, identical on both platforms. Check before
appending output. Limits are harness failures that bypass Python exception
handlers and still clean up VM frames/stack; keep the ordinary unbounded API
unchanged. Expose structured exception observations rather than parsing display
text. Runtime repairs beyond this observation/limit plumbing are separate work.

The host worker has a three-second wall timeout. The simulator app writes a
started marker before analysis; allow 30 seconds for launch and three seconds
after that marker for execution/result delivery. Poll from the controller and
terminate the app on timeout. Cap controller-captured stdout/stderr at 64 KiB;
cap each JSON result at 1 MiB. Neither launch failure nor limit exhaustion can
be recorded as a semantic gap.

JSON reports use schema version 1 and include run/case IDs, platform, milestone,
classification, observed stage/outcome, whether VM execution began, stdout,
structured diagnostics/exception, and mismatch details. The combined report
requires exactly one result per selected case per platform and checks parity.

### Acceptance checks for simulator infrastructure

Before bulk migration, prove success, runtime error with partial output,
analysis rejection, and nested capability rejection on both targets. Exercise
instruction/output limits on both. Controller tests cover launch timeout,
execution timeout, crash, stale/missing result, wrong case ID, and cleanup after
interruption. Assert that missing SDK/runtime and a failed target never yield a
green combined report. Verify one-case and through-milestone filters select
identical inventories on host and simulator.

## Repository structure

Keep the established `spec/runtime/` corpus and organize it by behavior:

```text
INTERPRETER_TEST_PLAN.md
M61.md ... M64.md
spec/runtime/
  README.md                         # authoring and reproduction guide
  coverage.toml                     # requirements -> case IDs; no goldens
  values/
    integer_precision/
      case.toml
      main.py
      stdout.txt
  expressions/ ...
  assignments/ ...
  control/ ...
  functions/ ...
  collections/ ...
  comprehensions/ ...
  objects/ ...
  records/ ...
  exceptions/ ...
  contexts/ ...
  scenarios/ ...
  admission/ ...                    # checked rejection, no VM entry
  capabilities/ ...                 # explicit unsupported-boundary controls
tools/applepie-functional/
  src/lib.rs                        # shared target-side worker and C entry
  src/main.rs                       # host subprocess entry
  tests/catalogue.rs                # host workspace regression gate
  ios/                              # minimal simulator app
scripts/functional.py               # strict discovery, controller, parity and reports
scripts/test-functional.py          # controller contract tests
scripts/spec-check.py               # pinned-Python oracle entry point
```

The tree above is implemented. A case directory keeps
source, output, and metadata together for review. One case
has one source file and one outcome. There are no shared Python helpers that
silently introduce project imports or hide the behavior under test.

Use descriptive, stable IDs such as `functions.defaults.definition_once` and
`contexts.exit.failure_replaces_body_error`. IDs survive directory moves.
`coverage.toml` maps the requirements below to these IDs and records gaps;
it does not repeat expected output or exception details.

Proposed `case.toml` for a successful case:

```toml
schema = 1
id = "functions.defaults.definition_once"
milestone = 62
state = "active"
source = "main.py"
stdout = "stdout.txt"
outcome = "success"
tags = ["functions", "defaults", "evaluation-order"]
```

For a runtime error, use `outcome = "runtime_error"` plus:

```toml
[exception]
class = "ValueError"
line = 8
# Optional exact message, column, and ordered cause-chain expectations
# are used only when those details are the purpose of the case.
```

For `outcome = "analysis_error"`, declare expected diagnostic codes and source
locations; require empty stdout and no execution. For `outcome =
"capability_error"`, require successful analysis, the exact capability label
and location, empty stdout, and no execution. These are boundary controls,
reported separately from executable runtime coverage.

The schema must reject unknown fields, duplicate IDs, invalid stage/outcome
combinations, escaping paths, missing or orphaned files, invalid line numbers,
and oversized fixtures. `source` and `stdout` paths are local to the case
directory. Absence of a diagnostic expectation means no diagnostics, not
“ignore diagnostics.” Empty output is represented by an empty golden file.

## What individual tests look like

Use a short program with one main behavioral claim. Print results and compact
event traces; rely on the runner to assert them. For example, a default
argument test can use:

```python
def default_value() -> int:
    print("default")
    return 7

def choose(value: int = default_value()) -> int:
    return value

print(choose())
print(choose(3))
print(choose())
```

The golden output is:

```text
default
7
3
7
```

The program must first pass the checked frontend. Only then does execution
prove that the default is evaluated once at definition and reused. Tests of
`assert` itself use `assert`; other cases should not hide all their observations
behind assertions inside the program.

For every applicable family cover an ordinary case, an empty/boundary case,
ordering or aliasing, and a failure path. Do not mechanically multiply all
combinations. Split a regression when it has a distinct failure mechanism;
keep closely related observations together when the output stays readable.

Output is exact, including spaces, Unicode, and the final newline. Do not sort
or normalize arbitrary stdout to hide a mismatch. For unordered sets, print
membership/equality/length or inspect elements in an explicit known order.
Avoid pointer addresses, timing, random seeds, ambient files, locale-sensitive
output, and uncontrolled iteration. Exception tracebacks are not stdout
goldens: compare structured exception observations, not formatted Python stacks.

## Coverage matrix

Each row is a requirement with the listed variants. During implementation,
every applicable variant gets a case ID in `coverage.toml`, an explicit gap,
or a documented language exclusion. A row is not complete because one happy
path passes. Existing cases are reused where their observations suffice.

### M61 — pipeline, values, and expressions

| Requirement | Cases and observations |
|---|---|
| P01 Admission before effects | Type mismatch, unresolved name, invalid call, and invalid control-flow/binding cases; prefix `print` never runs. |
| P02 Whole-program preflight | Unsupported code after a prefix effect, in an unused function/method, default, branch, or comprehension; no VM entry. |
| P03 Stage fidelity | Analysis failure, execution-input failure, capability failure, VM exception, and stdout mismatch are distinct; test unreachable public failure modes with harness tests. |
| P04 Isolation and harness failures | Fresh globals/VM per ordinary case; missing golden, wrong output, duplicate registration, timeout, and output overflow all fail correctly. |
| V01 Integers | Zero, negatives, crossing signed-64-bit boundaries, large exact arithmetic and comparisons, negative remainder, admitted bitwise operators. |
| V02 Numeric interactions | Int/float/bool equality, exact large-int comparisons, integral float formatting, division and zero-division, admitted overflow behavior. |
| V03 Strings | Empty, Unicode code points, escape sequences, concatenation, equality, length, admitted indexing/slicing and boundary errors. |
| V04 Scalar and nested output | Booleans, None, empty collections, nested values, quoting/escaping, multi-argument print, empty print, final newline. |
| E01 Evaluation order | Operands and side-effecting calls once, left-to-right sequencing where required, RHS before assignment target evaluation. |
| E02 Conditional evaluation | `and`, `or`, conditional expression, skipped effects/errors, truthiness, selected operand values. |
| E03 Comparisons | All admitted comparisons, chained middle operand once, later link skipped, `is`/`is not` only for admitted values. |
| E04 Finite syntax | Assignment expressions and scope, f-strings in the admitted subset, static type aliases without runtime effects. |
| E05 Assignment targets | Chained assignment shares one RHS; nested and starred unpacking; empty/too-few/too-many inputs; effect order and partial target updates on failure. |

### M62 — functions, collections, and control flow

| Requirement | Cases and observations |
|---|---|
| F01 Ordinary calls | Return values, None/fallthrough, recursion, nested calls, lambdas, callable values, module definition and rebinding order. |
| F02 Parameters and defaults | Positional-only, keyword-only, mixed keywords, required/defaulted parameters, definition-time evaluation and mutable default sharing. |
| F03 Expanded calls | Fixed tuple `*`, ordinary `*args`/`**kwargs`, empty captures, mixed expansions, callee/argument evaluation order. TypedDict expansion is also required by R04. |
| F04 Binding failures | Missing, duplicate, excess, and unexpected arguments: analysis rejection where statically known; runtime failure only for an admitted dynamic route. |
| F05 Lexical scopes | Globals, locals, shadowing, nested captures, shared closure mutation, transitive captures, captured value surviving its defining frame. |
| F06 Static types at runtime | Admitted generics, aliases, narrowed unions, higher-order calls; erased annotations do not alter observable values. |
| C01 Lists | Construction, indexing, negative indices, boundaries, every admitted list method with empty/nonempty variants, return values, alias visibility. |
| C02 Slices and mutation | Positive/negative/omitted bounds and steps, reads and writes, extended-slice length mismatch, zero step, atomic failure, overlapping/self replacement. |
| C03 Tuples | Empty/singleton/nested tuples, concat, indexing, unpacking, equality, tuple keys, immutability boundary. |
| C04 Dictionaries | Construction order, duplicate keys, replacement versus insertion, admitted key operations/methods, missing keys, key/value alias behavior. |
| C05 Numeric keys | Bool/int/integral-float equal keys, retained representative, large integers, consistency between dictionaries and sets. |
| C06 Sets | Empty and duplicates, membership, every admitted mutating/nonmutating method, operators and in-place variants, self/aliased operands, empty/missing-element errors. |
| C07 Nested aliasing | Shared inner collections, shallow copying, list item `+=`, chained references, mutation observed through all aliases. |
| L01 Branches and loops | Zero/one/multiple iterations, while/for, nested break/continue, loop `else` on exhaustion versus break, return from a loop. |
| L02 Iterators | Every admitted iterable kind, live list mutation, dictionary/set invalidation, independent nested iterators, iterator cleanup on exits. |
| Q01 Comprehensions | List/dict/set, zero results, multiple clauses and filters, unpack targets, outer-name shadowing, captures, iterable/key/value evaluation order. |
| Q02 Comprehension failures | Later iterable/filter/result error, dict duplicate-key behavior, mutation during traversal, retained outer state and partial stdout. |

### M63 — classes and synthesized records

| Requirement | Cases and observations |
|---|---|
| O01 Class creation | Source declaration order, class initializer once, separate namespaces, default expressions and class-versus-instance state. |
| O02 Instances | Required fields, construction, self mutation, declared attribute read/write, class fields, shared mutable class defaults versus per-instance values. |
| O03 Methods | Bound call, saved method, receiver evaluated once, parameters/defaults/keywords, callbacks retaining their receiver. |
| O04 Construction failure | Initializer side effects before failure, exception propagation, no successfully returned instance, later construction still works. |
| O05 Generic/protocol classes | Admitted specialization erasure, structural implementors, explicit protocol bases and method lookup; static conformance failure prevents execution. |
| R01 Dataclass basics | Field order, positional/keyword construction, defaults, mutation, equality and representation, ClassVar exclusion. |
| R02 Dataclass signatures | `kw_only=True`, `KW_ONLY`, per-field `kw_only`, required keyword-only fields after positional defaults, direct `field(default=...)`, `init=False` forms. |
| R03 Dataclass synthesis | Factories once per required instance and never for an explicitly supplied init field; distinct mutable results; factory effects/errors; admitted InitVar/post-init behavior and every admitted decorator option. |
| R04 TypedDict | Direct/aliased/inherited declarations, required/optional keys, dictionary mutation/methods, finite `**` expansion, Unpack parameters, duplicate/missing keys and argument order. |
| R05 NamedTuple | Field/default order, construction, named/indexed access, iteration, unpacking, slicing, concat, equality and immutable writes. |
| R06 Enum | Distinct members, duplicate-value aliases, nominal equality/identity, admitted representation and member access. |
| R07 Marker resolution | Supported typing/dataclasses/enum imports and aliases, type-only names, unsupported decorators/options rejected before any source effect. |
| R08 Object lifetime | Instances/collections that refer to each other, saved methods, defaults and captures retained through allocation pressure; observable state survives collection. |

Expand R03 into explicit entries for `init`, `repr`, `eq`, `frozen`, `kw_only`,
`order`, `unsafe_hash`, `match_args`, and `slots`, plus field `init`,
`default`, `default_factory`, and `kw_only`. Each entry records its admitted
observable surface. Do not print an address-based default repr as a golden;
use a deterministic admitted observation or report a coverage gap. Options
without an admitted observation need an API supplement or a documented
boundary; they must not be marked covered merely because construction works.

### M64 — exceptions, cleanup, and composed programs

| Requirement | Cases and observations |
|---|---|
| X01 Raise and assert | Explicit raise, assert success/failure, laziness of assertion message, class/message/location, stdout preceding failure. |
| X02 Handler selection | Ordered typed handlers, admitted multi-type handlers, superclass matching, unmatched propagation, handler target binding and deletion. |
| X03 Active exceptions | Nested handling, bare re-raise restores the correct exception, new error inside a handler, no stale state after exits or suppression. |
| X04 Causes | Explicit cause, `from None`, chains through caught values and re-raise, cause expression order, errors while evaluating a cause; API supplement for spans/chains. |
| X05 Try/else | Else only on normal completion; error in else bypasses the try's handlers; returns and loop exits skip else. |
| X06 Finally exits | Normal, error, return, break, continue; nested finally order; exactly-once cleanup; replacement or preservation of pending transfer as Python requires. |
| X07 With entry | Manager expression and entry once, written-order entry, target binding/unpacking, first/later entry failure and binding failure. |
| X08 With exit | Reverse cleanup, normal/error arguments, suppression/propagation, return/break/continue, exit failure replacing pending error, nested managers and finally. |
| X09 Recovery | Uncaught and caught failure followed by another run on an embedding VM; globals/reset behavior follows the documented VM API; no stale frames/handlers/iterators. |
| S01 Aggregation program | Typed rows -> filtering/comprehensions -> dictionaries/sets -> ordered summary; empty data, duplicates, and large integer totals. |
| S02 Stateful workflow | Classes and records + callbacks/closures + validation branches; print ordered transitions and final state. |
| S03 Resource workflow | In-memory context manager + processing failure + suppression/finally; exact event trace and final state without filesystem access. |
| S04 Allocation pressure | Repeat representative call/object/collection/cleanup scenarios with forced collection in the test driver; same source and output, no crashes or state loss. |

For cases the checker cannot admit, retain the rejection control and record
the unavailable runtime variant explicitly. Do not weaken checking, add
ignored diagnostics, or silently reinterpret an intended runtime-error case
as a checker success. Memory instrumentation and structured exception details
supplement the functional program; they do not replace its analysis/output test.

## Expectations, oracle, and incomplete coverage

- Goldens are reviewed requirements. Neither target runner rewrites them to
  make a failing interpreter pass. Authors edit and review expectations explicitly.
- Exact CPython 3.15.0 runs on the host and verifies desired successful and
  runtime-error outcomes, including targets currently recorded as known gaps.
  Both ApplePie targets use those same goldens. Python does not determine
  ApplePie's static admission result and is not installed inside the simulator.
  Use the same source snapshot, bounded time/output, and no ambient modules.
- Reuse the repository's pin and `just runtime-check` entry point. A missing
  pinned interpreter fails the oracle gate. Local rc2 comparison is development
  evidence and cannot satisfy release validation.
- Fixture `state = "known_gap"` retains its desired outcome and adds an owner
  milestone, reason, resolution condition, and precise observed outcome under
  `[gap.observed]`, using the ordinary outcome schema and a separate stdout file.
  Run it on both platforms every time. An exact recorded match is KNOWN GAP;
  a changed failure is CHANGED GAP; matching the desired outcome is UNEXPECTED
  PASS until manually promoted. The latter two fail the regression gate.
  The same recorded observation must match both platforms; a parity mismatch
  fails even if one platform matches the desired behavior. No wildcard errors,
  crashes, timeouts, or limit exhaustion are acceptable gap observations.
  A known analysis rejection contributes zero runtime-execution coverage.
- Capability controls have their own IDs and expected capability failures.
  For example, the current factory-preflight control and the required factory
  execution case are separate claims. The former cannot close the latter.
- `coverage.toml` also records planned variants that have no fixture yet.
  Reports distinguish missing fixture, blocked implementation, active pass,
  active fail, and documented exclusion. No percentage counts blockers or
  exclusions as executable behavior.

## Migration and commands

M61 inventories and maps all 49 current programs before moving anything. Keep
the existing cases intact initially; split broad fixtures only when the
behavior and updated source-location expectations have been reviewed. Extract
stdout into golden files without changing bytes. Record old path -> new ID
and path, and verify every old expectation is preserved.

Move runtime expectations out of `spec/evidence.toml` when both the host and
oracle readers use the new schema. Leave its static specification evidence
in place. `LANGUAGE_SPEC.md` continues to render runtime evidence from the
single new source of truth. Do not maintain duplicate manifests or run a case
twice to conceal a migration gap.

Proposed commands, implemented in M61:

| Command | Contract |
|---|---|
| `just functional-check` | Run host and simulator regression suites, including every known gap, and require parity. Missing simulator infrastructure fails. |
| `just functional-check-host` | Run the offline host regression suite, also included in `just check` through workspace tests. |
| `just functional-check-simulator` | Run the same selected corpus on iOS Simulator and produce per-case reports. |
| `just functional-case ID` | Run one case on both targets with stage and expected/actual differences; accept `--platform host` or `--platform simulator` for debugging. |
| `just functional-coverage` | Validate inventory and print requirements, missing variants, blockers, exclusions, and owner milestones. |
| `just functional-check-all` | Require every required variant through the selected milestone to exist and meet its desired outcome on both targets; known gaps/missing cases fail. Default target is M64. |
| `just runtime-check` | Existing exact-Python host oracle gate, extended to the new corpus and per-case reporting. |

Forward `--through 61|62|63|64` and `--json PATH` through the functional commands.
M66 extends accepted selections through 69; its default is the implemented M66
slice. Use `--through 67` to include the new owned semantic findings.
The default selection includes all milestones. Keep ordinary `just check`
host-only; add the simulator suite to `just check-apple`, so `just release-check`
inherits actual simulator execution as well as existing library cross-builds.

The original test-delivery contract required fixtures or named supplements
for every variant, host and simulator execution with parity, oracle-verified
runtime goldens, and precise records for any known gaps. Its semantic gap
follow-up now additionally requires zero known gaps and a passing strict
`functional-check-all` run. Missing fixtures, missing target execution, and
harness failures prevent closure. M64 audits the cumulative suite. Existing
checker, legacy, pinned-Python, and Apple release requirements remain intact.

## Delivery order

1. [M61](M61.md): shared worker, host and simulator harnesses, lossless migration, admission controls,
   scalar/expression baseline, and machine-readable coverage inventory.
2. [M62](M62.md): functions, scopes, collections, loops, and comprehensions.
3. [M63](M63.md): class and record behavior, including visible M58/M59 gaps.
4. [M64](M64.md): exception/cleanup combinations, composed programs, recovery,
   and cumulative evidence audit.

The first implementation task is M61's schema and migration, followed by one
vertical example of each outcome. Before adding bulk cases, demonstrate that
the runner stops at a failed analysis stage, reports an intentional output
mismatch, and detects a deliberately bounded timeout. Then fill the matrix
in milestone order using the same conventions.

## Follow-up milestones

M49's later convergence record expands this closed historical corpus to 167
cases and adds checked-project execution. M65 packages checked execution for
Swift. [M66–M69](INTERPRETER_CONVERGENCE_PLAN.md) define the next evidence audit,
single-file findings, portable project corpus, and embedding hardening.

M66 registers four additional preflight controls and four newly discovered M67
semantic differences. The resulting 175-case inventory keeps the original
historical closure evidence intact. The M66 audit reports desired runtime
coverage separately from compile acceptance and explicitly owned findings.
