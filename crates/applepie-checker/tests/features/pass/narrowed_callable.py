# Feature: Calling through a narrowed Optional callable (ok)
# After `if f != None:` inside the function, the variable's view is the
# plain Callable: calls resolve with full argument and return checking.
# expect: ok
from typing import Callable

def install(f: Callable[[int], int] | None) -> int:
    if f != None:
        return f(3)
    return 0

print(install(None))
print(install(lambda x: x + 1))
