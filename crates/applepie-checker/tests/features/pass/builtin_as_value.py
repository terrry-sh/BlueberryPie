# Feature: Builtins as values
# The runtime builtins are bound names: they can be stored in a Callable,
# passed as arguments, and called through the binding.
# expect: ok
from typing import Callable

count: Callable[[list[int]], int] = len

xs: list[int] = [1, 2, 3]
n: int = count(xs)
print(n)
