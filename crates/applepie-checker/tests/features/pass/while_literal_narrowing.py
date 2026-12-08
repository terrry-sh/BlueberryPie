# Feature: Literal-equality narrowing through while (pass)
# `while` conditions refine through the same planners as `if`: the loop
# body sees the equality side of the test (typing spec "narrowing").
# expect: ok
from typing import Literal


def spin(mode: Literal["up", "down"]) -> int:
    n: int = 0
    while mode == "up":
        n = n + 1
    return n
