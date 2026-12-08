# Feature: Literal equality narrowing (pass)
# Comparing a name against a constant narrows it: the equality side sees
# exactly that literal (typing spec "narrowing"), and each failed test drops
# its literal from a union, so the fall-through path knows what remains.
# Operations on narrowed literals act as their base values.
# expect: ok
from typing import Literal


def pick(mode: Literal["fast", "slow", "auto"]) -> str:
    if mode == "fast":
        return "F"
    if mode == "slow":
        return "S"
    return mode


def step(n: int) -> int:
    if n == -1:
        return 0
    return n + 1


def gate(mode: Literal["on", "off"], force: bool) -> str:
    if mode == "on" and force:
        return "forced-on"
    return mode


class Tag:
    label: str | None

    def __init__(self, label: str | None) -> None:
        self.label = label

    def mark(self) -> str:
        if self.label == "x":
            return "X"
        return "-"
