# Feature: Member access on narrowed values (ok)
# After `if s != None:`, reads of the variable use the refined type, so
# fields and methods of the non-None side resolve normally inside.
# expect: ok
from typing import Protocol

class Shape(Protocol):
    area: int

    def scale(self, f: int) -> int:
        return 0

class Square:
    area: int

    def __init__(self, side: int) -> None:
        self.area = side * side

    def scale(self, f: int) -> int:
        return self.area * f

def make(flag: bool) -> Square | None:
    if flag:
        return Square(3)
    return None

s: Square | None = make(True)
if s != None:
    print(s.area)
    print(s.scale(2))
