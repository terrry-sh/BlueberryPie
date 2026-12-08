# Feature: Higher-order functions
# `Callable[[P], R]` works as a parameter type: a function value can be passed
# as an argument and invoked through the parameter.
# expect: ok
from typing import Callable

def apply(f: Callable[[int], int], v: int) -> int:
    return f(v)

def double(x: int) -> int:
    return x * 2

result: int = apply(double, 21)
