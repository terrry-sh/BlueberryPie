# Analysis acceptance contract

## Status and language boundary

This document defines the contract enforced by the M40 host implementation.
Acceptance metadata, interface assumptions, parser-depth protection, alias and
evaluation-order invalidation, verified predicates, runtime-protocol guards,
and recursive public error-type auditing are implemented. A current `Checked`
result means these checks passed. M46 additionally requires a finite concrete
type inventory for all observed variable bindings and function instances after
monomorphisation. An unresolved or expanding specialization cannot return a
checked result. [M40](M40.md) records the original host validation.
[M49](M49.md) records the later iOS device and simulator library builds
and execution on iOS Simulator.

ApplePie analyses the restricted Python profile in
[STATIC_ANALYSER.md](STATIC_ANALYSER.md) and [TYPING_SPEC.md](TYPING_SPEC.md).
Python 3.15 is the supported source profile; only the features admitted by
its rule catalogue are accepted. The executable evidence is validated against
exact CPython 3.15.0. Successful analysis does not claim support by the
earlier interpreter.
The analyser never executes, imports, or evaluates the user's Python program.

## Required obligations

An accepted program must satisfy each obligation for every admitted input
and reachable operation, subject to the dependency assumptions below:

| Operation | Obligation |
|---|---|
| Names and types | Resolve bindings and types within the admitted profile; diagnostic recovery and unresolved placeholders cannot justify successful value flow. |
| Calls | Bind arguments to the declared parameters, check their types and expansions, and use the checked return contract. |
| Assignment | Check values against the declared binding, field, or element type; respect invariant mutable containers and restricted writes. |
| Return | Check returned values against the result type and required return paths. |
| Attribute access | Establish that the receiver alternatives provide the member with a compatible type and binding behavior. |
| Initialization | Establish required instance fields before using a constructed object. |
| Mutation and flow | Retain a narrowed fact only while its justification holds, including after aliased writes, calls, and implicit dispatch in evaluation order. |
| Predicates | Permit narrowing only when the predicate implication is justified; TypeIs additionally requires a justified complement. |
| Imports | Check the reachable source graph and compare paired interfaces with implementations, or explicitly report the unverified contract as an assumption. |

These obligations do not prove termination, successful I/O, sufficient memory,
or absence of value-dependent exceptions such as division by zero or invalid
indices. They also do not establish behavior of external implementations
beyond their explicitly assumed contracts. A declared interface is evidence
of a requested contract, not evidence that its implementation obeys it.

## Project result API

`ProjectAnalysis::acceptance()` derives one of these outcomes from the current
aggregate and per-file diagnostics and the recorded assumptions:

| Result | Meaning |
|---|---|
| `Rejected` | At least one analysed file or project diagnostic reports failure. Diagnostics take precedence over assumptions. |
| `Checked` | The implemented checks passed and no unverified interface contracts remain in the analysed graph. |
| `CheckedWithAssumptions` | The implemented checks passed subject to one or more unverified interface contracts. |

Discovery or configuration failure returns `ProjectError`, with no acceptance
result. The presence of a type map or exported symbols is not itself evidence
of acceptance: diagnostic recovery can populate those structures.

`ProjectAnalysis::assumptions()` yields `DependencyAssumption` records in
canonical module order. Each record identifies `module`, `interface_path`, and
one reason:

- `MissingImplementation`: a selected `.pyi` has no sibling `.py`.
- `InterfaceVerificationDisabled`: a sibling `.py` exists, but
  `ProjectOptions::verify_interfaces` is false.

Missing implementation takes precedence if verification is also disabled.
Disabling interface comparison still checks the implementation's source. An
implementation error or a verified contract mismatch rejects the project.
Rejected analyses retain assumption records for inspection.

A focused entry includes transitive imports, re-exports, imports used only by
paired implementations, and the package parents of imported submodules.
Unreachable discovered files contribute neither assumptions nor public
interfaces to that focused result. A directory or complete configured-graph
check includes every selected module. Assumptions describe module contracts,
including declaration-only entry files, rather than just used export names.
Builtin, typing, dataclass, and enum declarations model explicit language
rules and are not external `.pyi` assumptions.

Interface assumptions do not prove a TypeIs or TypeGuard predicate body.
M40 enforces that separation across direct imports and re-exports; a
declaration-only body reports AP1014 and cannot narrow its callers. M41's
implemented `require-implementations` policy can reject conditional projects;
conditional checks remain available when that policy is disabled.

## CLI and embedded LSP

`applepie check` keeps per-file diagnostics and prints a project summary:
`project: checked`, `project: checked with interface assumptions`, or
`project: rejected`. Assumption lines identify the module, interface path,
and reason. Both checked outcomes exit successfully; rejected results and
project errors exit unsuccessfully.

Each LSP `textDocument/publishDiagnostics` notification produced by analysis
includes an additive `params.applepieAnalysis` extension, available identically
to framed clients and embedded `Server::handle_message` callers:

```json
{
  "scope": "project",
  "acceptance": "checkedWithAssumptions",
  "assumptions": [
    {
      "module": "service.api",
      "interfacePath": "/project/service/api.pyi",
      "reason": "missingImplementation"
    }
  ]
}
```

The acceptance strings are `rejected`, `checked`, and
`checkedWithAssumptions`. Reason strings are `missingImplementation` and
`interfaceVerificationDisabled`. Configured analysis uses project scope and
whole-graph acceptance, even if this document has no local diagnostics.
Standalone source analysis uses `scope: "document"` with no dependency
assumptions; it does not claim a whole project was checked.

When configured analysis cannot run, acceptance is `null`, `error` describes
the failure, and a transport-level `projectAnalysisFailed` diagnostic is
published at the document start. It is not an APxxxx source diagnostic.
The server does not fall back to standalone success or hover in that case.
A didClose notification clears diagnostics and carries no analysis metadata.
Clients must discard the closed document's previous metadata. Results are
synchronous observations; versioned snapshots and invalidation are M42 work.

## Regression evidence

- Checker `tests/project.rs`: checked pairs, missing implementations, disabled
  comparison, contract/body failures, re-exports, unused modules, transitive
  configured dependencies, private implementation imports, package parents,
  and diagnostic precedence.
- Checker `tests/checker.rs`: nested unresolved public annotations, contextual
  validation of dependent builtin callables, short-circuit alias mutation,
  and preservation of scalar snapshots after heap invalidation.
- CLI `tests/acceptance.rs`: successful conditional and checked outcomes,
  assumption text, rejected contracts, process exit status, and the M40
  predicate/alias false-acceptance controls.
- LSP `tests/embedded.rs`: checker/embedded/framed metadata parity, dependency
  failures, reanalysis after implementation changes, and configuration failure
  without standalone fallback, plus M40 predicate/alias diagnostic parity.

The complete M40 exit gates remain `just check-apple` and `just typing-report`.
