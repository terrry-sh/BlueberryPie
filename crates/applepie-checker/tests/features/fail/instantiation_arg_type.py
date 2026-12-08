# Feature: Instantiation argument type mismatch (rejected)
# `__init__` arguments are checked against its declared parameter types.
# expect: AP2031
class P:
    def __init__(self, x: int) -> None:
        z = 1

p = P("s")