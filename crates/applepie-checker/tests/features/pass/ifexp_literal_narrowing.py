# Feature: Literal-equality narrowing in conditional expressions (pass)
# A conditional expression refines its operands: the equality arm pins the
# literal, the else arm keeps the declared view.
# expect: ok
from typing import Literal


def pick(mode: Literal["a", "b"]) -> str:
    s: str = "A" if mode == "a" else "B"
    return s
