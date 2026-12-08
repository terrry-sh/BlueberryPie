# Feature: Callable argument type mismatch (rejected)
# Calling a Callable-typed value checks argument types against its declared
# parameter list.
# expect: AP2031
from typing import Callable

def twice(x: int) -> int:
    return x * 2

fn: Callable[[int], int] = twice
result: int = fn("s")