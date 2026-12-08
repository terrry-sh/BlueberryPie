# Feature: Mixing bare and valued returns (rejected)
# A bare `return` contributes `None` to return inference; combined with a
# value the inferred type is a union, which is not uniquely inferable.
# Declare an explicit union or `None` return type instead.
# expect: AP2022
def f(x: int):
    if x > 0:
        return x
    return
