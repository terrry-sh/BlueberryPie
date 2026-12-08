# Transitions

`step(State, Event) -> State` models a finite START/STOP enum. START yields a
running state and STOP yields a stopped state. `demo` checks both transitions.
This small model does not claim dynamic enum extension or unrestricted state
machine exhaustiveness.

Supported profile: Python 3.15. Checked graph:
`transitions/{model,rules,demo}` with no external implementation assumptions.
From the repository root, run:

```sh
cargo run -p applepie-cli -- check examples/strict/transitions
just reference-check
```

The applicable catalogue rules are `AP-RULE-DATACLASS-001`,
`AP-RULE-ENUM-001`, and `AP-RULE-CONSTRUCTOR-001`. `cases.toml` changes the
state payload from `bool` to `str` and requires AP2031. The example
intentionally excludes dynamic event registration, enum extension, transition
tables loaded at runtime, and a claim of general state-machine exhaustiveness.
