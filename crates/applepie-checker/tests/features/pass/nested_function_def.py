# Feature: Nested function definitions bind checked local callables.
# expect: ok
def outer(x: int) -> int:
    def inner(v: int) -> int:
        return v + 1
    return inner(x)
