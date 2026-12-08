# Feature: Lexical scope declarations (pass)
# expect: ok
from typing import Callable

def make() -> Callable[[], None]:
    n = 0

    def bump() -> None:
        nonlocal n
        n = n + 1

    return bump
