# Feature: Treating get's Optional result as present (rejected)
# `get(d, k)` returns `V | None`: the key may be absent. Using the result as
# a plain `V` without an annotation that admits `None` is a type error.
# expect: AP2010
d: dict[str, int] = {"a": 1}
v: int = get(d, "missing")
