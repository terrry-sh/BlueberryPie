# Feature: None narrowing through or-guards (ok)
# When an `or` of none-tests guards an early return, every disjunct is false
# on the fall-through path: both names are refined afterwards.
# expect: ok
from typing import Optional

def f(a: int | None, b: int | None) -> int:
    if a == None or b == None:
        return 0
    return a + b

print(f(1, 2), f(None, 2))
