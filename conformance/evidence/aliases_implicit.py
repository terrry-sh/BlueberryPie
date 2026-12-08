# upstream: aliases_implicit.py
# adapted existing behavior only
# Feature: User-defined type aliases (ok)
# A module-level assignment whose right side is purely type-shaped
# (`Vector = list[int]`, `Opt = Optional[int]`) declares an alias usable in
# any annotation — including aliases to classes.
# expect: ok
from typing import Optional

Vector = list[int]
xs: Vector = [1]
n: int = xs[0]

Row = Vector
row: Row = [2, 3]

Opt = Optional[int]
v: Opt = None
print(n, row, v)

class Point:
    x: int

    def __init__(self, x: int) -> None:
        self.x = x

P2 = Point
p: P2 = Point(3)
print(p.x)
