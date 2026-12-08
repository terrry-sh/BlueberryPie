# upstream: specialtypes_promotions.py
# adapted existing behavior only
# Feature: typing.Never / typing.NoReturn (pass)
# The bottom type (typing spec "special types"): accepted by every target,
# absorbs out of unions, and marks never-returning functions. `NoReturn` is
# the legacy spelling of the same type; diagnostics show `Never`.
# expect: ok
from typing import Never, NoReturn


def spin() -> NoReturn:
    n: int = 0
    while True:
        n = n + 1


x: int | Never = 1
y: Never | str = "s"
z: int = x
w: str = y
v: int = spin()
