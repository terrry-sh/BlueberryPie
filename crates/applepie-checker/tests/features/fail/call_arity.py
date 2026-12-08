# Feature: Call arity mismatch (rejected)
# A call must supply exactly the declared number of arguments.
# expect: AP2030
def f(x: int) -> int:
    return x

f(1, 2)
