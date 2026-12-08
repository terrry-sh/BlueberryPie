# Interpreter follow-up milestones M66–M69

> **Status: M66 audit complete; M67–M69 planned (2026-12-07).**
> M65 owns the shipped Swift embedding package. M66–M69 carry forward the four
> proposed follow-ups using the current repository.

## Starting point

[M49](M49.md) records completed checked CLI/REPL convergence, project execution,
and a compiler gate over 188 checker pass fixtures on 2026-12-04. Its release
report records 167 functional cases passing on each of host and iOS Simulator.
[M65](M65.md) provides checked source/project execution through an owned C result,
an XCFramework, a Swift wrapper, and a simulator smoke test. These are recorded
baseline results; implementation of these plans must capture fresh evidence.

Compiler acceptance establishes that bytecode can be emitted. Each semantic
claim also needs a bounded program with reviewed observable behavior. The next
work makes those claims traceable and closes any differences found by execution.

| Milestone | Deliverable | Dependency |
|---|---|---|
| [M66](M66.md) | Complete capability/evidence inventory and reproducible audit | Existing M49 and M61–M65 work |
| [M67](M67.md) | Close the audit's admitted single-file semantic gaps | M66 inventory and case ownership |
| [M68](M68.md) | Data-driven checked-project corpus on host and simulator | M66 inventory; reuse existing project runtime |
| [M69](M69.md) | Structured embedding results, configurable limits, cancellation, and ABI tests | Existing M65 API; M68 project fixtures |

Implement M66 first. M67 and M68 have separate case ownership; a shared runtime
fix must name both affected requirement IDs. M69 reuses their verified programs.
[M66's closure record](M66.md#closure-evidence) identifies the fresh execution
reports, full release gate, and owned findings. M67–M69 remain implementation
plans.

## Repository ownership

Use the existing checked frontend, compiler, VM, functional worker, and oracle.
Keep desired stdout and exceptions in the functional case manifests and goldens.
The audit registry links to those IDs; it does not copy output expectations.

| Location | Purpose |
|---|---|
| `spec/interpreter/coverage.toml` (new in M66) | Feature IDs, checker fixture mappings, runtime case IDs, boundaries, and gap owners |
| `tools/applepie-capabilities/` (new in M66) | Compile-only scanner using the production checked API |
| `scripts/interpreter-audit.py` (new in M66) | Validate inventory, combine evidence, and emit a report |
| `spec/runtime/<family>/<case>/` | Reviewed source, desired output, and error details |
| `spec/runtime/projects/<case>/` (new in M68) | Registered project files and a project case manifest |
| `scripts/functional.py` | Inventory, selection, transport, target execution, and parity |
| `tools/applepie-functional/src/` | Shared production-path worker and portable supplements |
| `crates/applepie-cli/tests/checked_capabilities.rs` | Existing compile gate; consume the shared scanner in M66 |
| `crates/applepie-cli/tests/checked_projects.rs` | Existing focused project/API regressions |
| `crates/applepie-ffi/`, `examples/swift-embedding/` | M65 ABI, package, and Swift integration; harden in M69 |

### Extending the functional inventory

M66 extends the admitted case/requirement milestone set from 61–64 to 61–69 in
the Python validator and CLI selection. Validate any Rust request assumptions
at the same time. Milestone 65 remains valid even when its evidence lives in
the Swift suite rather than a source fixture. Preserve `--through 64` and every
existing ID, migration source hash, and runtime golden.

Put the supported milestone range and default selection in one controller
definition. Raise the default through the milestone currently under development
when its cases are registered. Future planned rows stay in the audit registry;
register actual functional requirements with their fixtures. Validate both
registries together so an uncovered planned feature is visible in the audit.
Do not add placeholder passing cases or bypass the existing orphan-file checks.

M61–M64's 56 requirement IDs remain stable. New source/project functional
requirements use I67_01–I67_06 and I68_01–I68_10 in the runtime ledger. The
A66 audit obligations and I69 public-ABI obligations live in the audit registry;
they reference the appropriate controller/C/Swift tests and runtime case IDs.
They do not require fake source programs in the runtime ledger. I66_01 is a
real source-level preflight control registered by M66.

M66 replaces the controller's table-text discovery with explicit
`functional-requirements` comment markers in a fixed list of plan files. Add a
marker listing the original 56 IDs to `INTERPRETER_TEST_PLAN.md`; M67/M68 already
declare their future IDs below. Register each future marker with the controller
when its ledger rows are implemented, and preserve plan/ledger equality checks.
Reject duplicate/malformed markers and unknown or orphan rows. Planned IDs are
visible in the audit before their runtime ledger rows are implemented.

### Evidence rules

1. Every compiler pass fixture is discovered from the filesystem and mapped to
   at least one feature. Record its source digest. A fixed count such as 188 is
   historical evidence, not a discovery limit.
2. Every capability boundary has a reviewed reason and a control that proves
   rejection before VM entry. An internal error, crash, timeout, or missing
   target is a failing audit result.
3. A static-only fixture has a concrete reason and, where a runtime construct is
   involved, a link to a bounded runtime representative. Never automatically
   execute all checker fixtures: some intentionally contain infinite loops or
   uncalled functions.
4. A verified behavior links to exact CPython 3.15.0 evidence and observations
   from both host and simulator. Compare stdout, outcome, exception class and
   source location, plus each requested supplement. Do not infer runtime
   coverage from successful compilation or a library cross-build.
5. Keep `known_gap` desired outcomes separate from observed differences. Each
   gap has one implementation owner. M67/M68 strict closure requires zero owned
   gaps and no missing required variants. Reporting a difference is valid M66
   audit delivery; it does not satisfy a later semantic closure requirement.
6. Reports identify the checkout revision and dirty state, compiler/source
   fingerprint, input manifests/goldens, Python version, and target environment.
   Stale or partial reports cannot establish closure.

## Commands and release policy

Existing commands remain authoritative: `just check`, `just check-apple`,
`just runtime-check`, `just functional-check-all`, `just release-check`, and
`just swift-check`. M66 implements the audit recipes below. Pass `--collect` for fresh execution,
or `--runtime-json` plus `--oracle-json` to validate existing content-bound
receipts. Without either, the compile report explicitly leaves runtime evidence
missing:

```sh
just interpreter-audit --collect --json target/interpreter-audit/latest.json
just interpreter-audit-all --collect --through 66 --json target/interpreter-audit/closure.json
```

`interpreter-audit` checks complete inventory and reports semantic gaps;
`interpreter-audit-all` additionally requires all features selected for closure
to have current passing evidence and no owned gaps. Neither command runs
arbitrary checker fixtures as programs. Missing oracle/target evidence is
explicitly incomplete. A diagnostic host-only invocation may succeed at
collecting a report, but cannot report full semantic closure.

Both audit commands accept `--through 66|67|68|69`; the default is the highest
implemented milestone. Include baseline features and obligations owned at or
below that milestone. Report later owned findings separately, so M66 can deliver
its inventory while M67–M69 remain planned. An explicit closure selection must
not omit a finding owned by that selection.

M66 adds inventory validation to the host workspace gate. M67/M68 require their
strict functional and audit gates in addition to the existing release gate.
M69 adds packaged Swift/C compatibility execution to `release-check`; preserve
the existing required checks. Distinguish a report command from a passing gate
in both exit codes and documentation.

## Boundaries and completion records

The source language stays the existing checked Python 3.15 profile. No arbitrary
standard-library loading, dynamic code execution, new async/generator syntax,
or persistent embedding sessions are included. Existing analysis and execution
budgets remain in force. Tests use temporary local inputs and explicit cleanup.

Every milestone closure records the date, exact commands, report paths and
digests, tested target architectures, and remaining intentional boundaries.
Physical-device execution requires separate hardware evidence; device linking
and simulator execution retain their distinct labels. Keep legacy Rust API
compatibility until a separately scoped migration removes it.
