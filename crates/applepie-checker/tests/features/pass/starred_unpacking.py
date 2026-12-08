# Feature: Starred unpacking over a fixed tuple.
# expect: ok
a, *rest = (1, 2, 3)
