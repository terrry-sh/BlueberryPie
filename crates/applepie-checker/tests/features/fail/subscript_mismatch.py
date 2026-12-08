# Feature: Subscript on a non-container (rejected)
# `x[i]` requires x to be a list or dict.
# expect: AP2060
value: int = 5
x: int = value[0]
