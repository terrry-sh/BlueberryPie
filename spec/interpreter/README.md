# Interpreter audit evidence

`coverage.toml` is the explicit mapping between checker fixtures, feature
contracts, runtime cases, and compiler capability classifications. Desired
output and exceptions stay in `spec/runtime`; the registry links to case IDs.
`probes/` contains negative sources compiled without executing their bytecode.

## Commands

```sh
# Validate coverage and classification ownership without claiming execution.
just interpreter-audit --inventory-only

# Compile every checker pass fixture and retained guard probe.
# Runtime evidence remains missing without receipts or --collect.
just interpreter-audit

# Collect current host, simulator, and exact-Python receipts and close M66.
just interpreter-audit-all --collect --through 66 --json target/interpreter-audit/m66-closure.json
```

Select exact CPython 3.15.0 with `APPLEPIE_PY315` when needed. Simulator
execution requires full Xcode and an installed runtime. Old receipts without
content identities cannot satisfy the audit. Reports bind compiler/controller
sources, case files, metadata, expected outputs, coverage mappings, and plan
requirement markers. They keep compile acceptance separate from runtime proof.

To inspect a later closure, reuse the `receipts.runtime` and `receipts.oracle`
paths from the M66 report:

```sh
just interpreter-audit-all --through 67 --runtime-json PATH_TO_RUNTIME_JSON --oracle-json PATH_TO_ORACLE_JSON
```

That command currently fails intentionally: M67 owns four demonstrated
semantic differences and five guard-reachability reviews. See [M67](../../M67.md)
for the reproductions and implementation starting points. Known differences
retain desired goldens and exact observed outcomes. The registry must be
updated when a difference is fixed; changed or unexpected observations fail
rather than silently being treated as passing evidence.

## Current classifications

There are 28 compiler capability families: 19 defensive guards with negative
checker probes, two demonstrated admitted capability gaps, one operand-width
boundary, one project-input context requirement, and five remaining reviews.
A rejected narrow probe proves only that rejection. It does not prove a guard
unreachable for every generic, alias, or combined-marker context.

The strict M66 audit passes with those M67 findings explicitly owned. It does
not claim M67–M69 complete or count a known difference as correct runtime
behavior. Source/program execution is limited to reviewed bounded functional
fixtures; checker pass sources, including intentionally infinite functions,
are compiled without execution.

See [M66 closure evidence](../../M66.md#closure-evidence) and the
[follow-up plan](../../INTERPRETER_CONVERGENCE_PLAN.md) for ownership and gates.
