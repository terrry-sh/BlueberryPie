# Reference-corpus performance note

This is a reproducible host observation, not a universal device target. It
measures release CLI startup, project loading, and analysis together. M42 still
owns in-process cold/warm snapshot, dependency-recheck, cancellation-distance,
and controlled-runner regression thresholds.

Recorded 2026-10-10 on an Apple M2 arm64 host with 24 GiB RAM and
`rustc 1.98.1 (48a229cea 2026-09-01)`. After
`cargo build --release -p applepie-cli`, 100 warmed process launches produced:

| Project | Python source | Median | p95 | One-run maximum RSS |
|---|---:|---:|---:|---:|
| configuration (one project, four modules) | 1,275 bytes | 3.371 ms | 3.514 ms | 4,390,912 bytes |
| transform_client + transforms (two projects, four modules) | 546 bytes | 3.145 ms | 3.245 ms | 3,948,544 bytes |

The historical latency observation was recorded with this driver:

```sh
python3.14 -B examples/strict/tests/measure.py --runs 100
```

Current `just reference-measure` uses CPython 3.15 and produces a new
observation; the values above are not a 3.15 performance claim.

Peak resident size was sampled separately so it includes a single release CLI
process rather than the measurement driver:

```sh
/usr/bin/time -l target/release/applepie check examples/strict/configuration
/usr/bin/time -l target/release/applepie check examples/strict/transform_client
```

The corpus is intentionally tiny, and millisecond differences at this scale
are dominated by process launch and host noise. These numbers establish the
requested reference note; they are not yet suitable as CI thresholds.
