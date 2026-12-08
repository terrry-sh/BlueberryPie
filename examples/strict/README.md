# Strict reference libraries

These libraries are controlled Python 3.15 examples. Each manifest requires
implementation checking. Run `just reference-check` from the repository root
to type-check every project, execute the behavior harness with CPython 3.15.0,
apply three unsafe edits in disposable copies, and run the transform client's
embedded-LSP dependency-edit scenario. `transform_client` reaches `transforms`
through a declared local path dependency. The harness supplies only those four
source roots on its import path.

The inputs are already statically typed. The examples do not validate
arbitrary JSON, discover packages, or claim general Python ecosystem support.
`blockers.toml` records the baseline failures that drove two checker additions.
`backlog.toml` records implemented, accepted-for-investigation, deferred, and
deliberately excluded candidates without claiming that any candidate is
currently supported.

`PERFORMANCE.md` records the host, corpus sizes, release CLI latency, and peak
resident size for the small and local-dependency graphs. Run
`just reference-measure` for a current 3.15 observation; the recorded figures
predate the 3.15-only profile and are not a timing gate.

M42's asynchronous scheduling and full M41 catalogue breadth are still
pending; this corpus does not satisfy the M43 release criteria by itself.
