# Feature: A tuple is not a list (fail)
# Fixed-length products replaced the shared list shape: `list[int]` accepts
# only list literals, and a tuple literal needs a `tuple[...]` declaration
# (typing spec: tuple and list are distinct types).
# expect: AP2010
pair: list[int] = (1, 2)
