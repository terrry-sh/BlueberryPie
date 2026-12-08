# Feature: Return type mismatch (rejected)
# A returned value must match the declared return type.
# expect: AP2020
def f(x: int) -> int:
    return "a"
