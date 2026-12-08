# Transforms

`map_values[T, U](list[T], Callable[[T], U]) -> list[U]` keeps input order,
supports empty input, and creates a new list. The package explicitly exports
the function. It uses ordinary Python list concatenation so the code also
runs under CPython.

Supported profile: Python 3.15. Checked graph:
`transforms/{operations,__init__}` plus the complete `transform_client` local
dependency graph. From the repository root, run:

```sh
cargo run -p applepie-cli -- check examples/strict/transforms
cargo run -p applepie-cli -- check examples/strict/transform_client
just reference-check
```

The applicable catalogue rules are `AP-RULE-CALL-GENERIC-001`,
`AP-RULE-CALL-VARIANCE-001`, and `AP-RULE-IMPORT-STATIC-001`. `cases.toml`
passes `list[int]` to a callback accepting `str` and requires AP2032. The LSP
scenario also changes the dependency's return type without saving, then checks
the consumer diagnostic and repaired hover. The example intentionally excludes
arbitrary iterables, ParamSpec/TypeVarTuple, unchecked package discovery, and
in-place mutation of the input list.
