# Feature: NoReturn call ends the block (pass)
# A bare call to a function declared `Never`/`NoReturn` never returns
# (typing spec "Never"): the branch it appears in cannot fall off its end,
# so the missing-return check is satisfied without another `return`.
# expect: ok
from typing import NoReturn


def bail() -> NoReturn:
    n: int = 0
    while True:
        n = n + 1


def check(x: int) -> int:
    if x < 0:
        bail()
    return x + 1
