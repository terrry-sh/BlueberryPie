# M42 controlled-analysis performance baseline

This is a reproducible host observation, not a universal device target. The
latency measurements run in one warmed release process, but each “cold” sample
constructs a fresh analysis with no semantic-result reuse. The ordinary quality
gate continues to rely on deterministic input, work, diagnostic, framing, and
queue limits rather than wall-clock timing.

Recorded 2026-10-11 on a Mac mini with an Apple M2 (8 cores), 24 GB RAM, arm64,
macOS 27.0 (26A428), and `rustc 1.98.1 (48a229cea 2026-09-01)`.

| Operation | Fixed input | Median | p95 | Same-runner regression threshold |
|---|---:|---:|---:|---:|
| Fresh standalone controlled analysis | 253 Python bytes | 0.069 ms | 0.105 ms | p95 ≤ 1.0 ms |
| Fresh configured-project analysis | 1,275 Python bytes, 4 modules | 0.496 ms | 0.748 ms | p95 ≤ 5.0 ms |
| Unchanged cached hover | 253-byte open document | 0.001 ms | 0.001 ms | p95 ≤ 0.05 ms |
| Unsaved dependency edit and conservative recheck | 445 open-buffer bytes, 2 projects | 0.498 ms | 0.522 ms | p95 ≤ 5.0 ms |

The complete 100-sample measurement process reached 5,275,648 bytes maximum
resident set size. The same-runner regression threshold is 16 MiB. This covers
the measurement binary, checker/LSP state, fixed corpora, and all four loops; it
is not a process-wide memory guarantee for arbitrary projects.

The deterministic cancellation case pauses at checkpoint 7, the first nested
type-relation checkpoint after six parser/validation/resolution/checker-entry
checkpoints. Cancellation is signalled while paused and observed by that same
checkpoint before its work charge, so the measured post-signal work distance is
zero charged units (one polling boundary). The same process then completes a
normal analysis, proving recovery.

Reproduce latency and cancellation metadata with:

```sh
cargo build --release -p applepie-m42-measure
target/release/applepie-m42-measure --runs 100
```

Reproduce peak resident memory on macOS with:

```sh
/usr/bin/time -l target/release/applepie-m42-measure --runs 100
```

The exact values will vary with CPU state, allocator, compiler, and OS. Apply
the thresholds only to the recorded runner class and investigate sustained
regressions with the raw sample command; do not treat them as device promises.
