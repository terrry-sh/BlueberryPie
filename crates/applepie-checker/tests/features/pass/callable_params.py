# Feature: Callable parameter lists (ok)
# Callable[[A, B], R] declares parameter types: assignments are checked and
# calls verify arity and argument types.
# expect: ok
from typing import Callable

def twice(x: int) -> int:
    return x * 2

fn: Callable[[int], int] = twice
result: int = fn(5)
adder: Callable[[int], int] = lambda x: x + 1