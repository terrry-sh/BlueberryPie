# Feature: Short-circuit operators yield operands
# `and`/`or` are not boolean-coercing: `a or b` is `a` when truthy, else `b`,
# so their static type is the union of both operands. This is the sanctioned
# defaulting idiom for Optionals.
# expect: ok
name: str = "" or "default"
count: int = 7 and 0

d: dict[str, int] = {"a": 1}
maybe: int | None = get(d, "missing") or None
filled: int | None = maybe or 5
print(name, count, filled)
