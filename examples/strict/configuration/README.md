# Configuration

`validate(Config) -> ValidConfig | ConfigError` checks a finite TypedDict
with `host: str` and `port: int`. The `ok` literal tag selects either valid
host/port fields or an error message. `demo.describe` handles both branches.
This contract starts from a typed record; it does not parse unchecked JSON.

Supported profile: Python 3.15. Checked graph:
`configuration/{model,validate,demo}` with no external implementation
assumptions. From the repository root, run:

```sh
cargo run -p applepie-cli -- check examples/strict/configuration
just reference-check
```

The applicable catalogue rules are `AP-RULE-TDICT-UNION-001` for common-key
reads and tag refinement, and `AP-RULE-TDICT-SHAPE-001` for the finite input
shape. `cases.toml` changes the integer port to a string and requires AP2010.
The example intentionally excludes unchecked JSON decoding, optional unknown
keys, arbitrary mappings, and dynamic schema discovery.
