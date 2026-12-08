# Feature: Lambda expressions
# An anonymous function assigns to a Callable annotation; its body is
# type-checked, and lambda parameters may omit annotations in M8.
# expect: ok
from typing import Callable

increment: Callable[[int], int] = lambda x: x + 1
