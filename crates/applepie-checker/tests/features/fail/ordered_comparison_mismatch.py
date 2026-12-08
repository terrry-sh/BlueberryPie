# Feature: Ordering values of mismatched types (rejected)
# `1 < "two"` raises TypeError at runtime on every execution, so the checker
# rejects it statically. Equality remains allowed (it is total).
# expect: AP2050
bad: bool = 1 < "two"
