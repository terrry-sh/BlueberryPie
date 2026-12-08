# Feature: Membership in a non-container (rejected)
# Only lists, dicts, and strings support `in` at runtime; a scalar has no
# membership semantics.
# expect: AP2060
ok: bool = 1 in 5
