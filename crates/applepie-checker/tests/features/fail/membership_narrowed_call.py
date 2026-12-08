# Feature: Membership narrowing pins the branch type (fail)
# Inside `mode in ("fast",)` the view is exactly Literal["fast"]; passing it
# where only another literal is admitted is a call-argument error.
# expect: AP2031
from typing import Literal


def take(m: Literal["auto"]) -> None:
    return None


def f(mode: Literal["fast", "auto"]) -> None:
    if mode in ("fast",):
        take(mode)
