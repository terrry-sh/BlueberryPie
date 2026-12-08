# Feature: Default argument values
# expect: ok
def f(x: int = 1) -> int:
    return x

a: int = f()
b: int = f(2)
