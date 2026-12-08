# Feature: Membership narrowing (pass)
# `x in (c1, c2)` against constants narrows like chained equality (typing
# spec "narrowing"): the true side holds exactly one of the listed literals,
# and the false side drops each matching member from a union.
# expect: ok
from typing import Literal


def pick(mode: Literal["fast", "slow", "auto"]) -> str:
    if mode in ("fast", "slow"):
        return "known"
    return mode


def off_only(mode: Literal["on", "off"], forced: bool) -> str:
    if mode not in ("on",) and forced:
        return "off-forced"
    return mode


class Tag:
    label: str | None

    def __init__(self, label: str | None) -> None:
        self.label = label

    def special(self) -> bool:
        if self.label in ("x", "y"):
            return True
        return False
