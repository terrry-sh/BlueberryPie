# Feature: Parameter default values are checked
# expect: AP2010
def f(x: int = "bad") -> int:
    return x
