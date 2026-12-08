# Feature: Bare return with a non-None return type (rejected)
# `return` without a value requires a `-> None` return type.
# expect: AP2021
def f(x: int) -> int:
    return
