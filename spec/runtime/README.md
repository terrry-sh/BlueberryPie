# Checked interpreter functional cases

Each case directory contains `case.toml`, `main.py`, and `stdout.txt`. The
source is analysed by the production checked frontend on the execution target,
validated for binding input, compiled, and run in a fresh VM. `stdout.txt` is
an exact byte-for-byte golden, including its final newline. Error cases keep
partial output in the same file and declare structured details in `case.toml`.

Use a stable dotted ID and one main behavioral claim. Add the ID to
`coverage.toml` and update its `missing` list only for variants the fixture
actually exercises. The inventory validator rejects unknown fields, duplicate
IDs, missing and orphaned files, escaping paths, and invalid expectations.
`migration.json` records the original 49 source paths and expectations.
Source hashes and historical runtime output remain fixed. A historical
capability rejection can be promoted to success when that capability is
implemented; its new output must pass the exact Python oracle. The two legacy
dataclass preflight controls now execute successfully; their literal
`must not run` text is preserved as part of the original source bytes.

Run one case on the host with:

```sh
just functional-case exceptions.assert_lazy --platform host
```

Run both targets with `just functional-check`, or inspect outstanding variants
with `just functional-coverage`. `just functional-check-all` requires every
required variant to exist and match its desired outcome. It is intentionally
red while `coverage.toml` has missing variants. Reports are written under
`target/functional/`.

Do not regenerate goldens from ApplePie output. Review the source and intended
Python behavior, edit the golden explicitly, and run `just runtime-check` with
exact CPython 3.15.0. A local prerelease may help develop a case but does not
satisfy the pinned oracle gate. The Python oracle does not judge ApplePie's
analysis or capability controls.

The simulator path requires full Xcode, an installed iOS runtime, and the Rust
simulator standard library. `APPLEPIE_SIMULATOR_UDID` selects an existing
available device; otherwise the controller creates and cleans up a temporary
iPhone simulator. The app and data written by the controller are test-only.
