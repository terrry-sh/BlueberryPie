# Feature: checked assertions do not introduce static narrowing.
# expect: ok
value: bool = True
assert value
assert value, "expected a true value"
