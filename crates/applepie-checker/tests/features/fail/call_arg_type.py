# Feature: Call argument type mismatch (rejected)
# Each argument must match its parameter's declared type.
# expect: AP2031
def f(x: int) -> int:
    return x

f("s")
