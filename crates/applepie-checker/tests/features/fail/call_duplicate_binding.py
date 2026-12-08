# Feature: A fixed parameter cannot be supplied twice
# expect: AP2030
def f(x: int) -> int:
    return x

f(1, x=2)
