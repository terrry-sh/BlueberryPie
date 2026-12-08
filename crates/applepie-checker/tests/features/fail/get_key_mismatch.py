# Feature: get with a mismatched key type (rejected)
# `get(d, k)` requires k to match the dict's declared key type, mirroring
# subscript key checking.
# expect: AP2060
d: dict[str, int] = {"a": 1}
v: int | None = get(d, 1)
