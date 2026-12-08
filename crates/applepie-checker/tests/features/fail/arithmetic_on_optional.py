# Feature: Arithmetic on an Optional (rejected)
# `get` yields `V | None`, and arithmetic with a possibly-absent value would
# raise TypeError when the key is missing; Optionals must stay in Optional
# slots (see pass/optional_workflow.py).
# expect: AP2050
d: dict[str, int] = {"a": 1}
maybe: int | None = get(d, "a")
y: int = maybe + 1
