# Feature: Protocol-typed variables and returns
# Structural substitutability applies wherever a value flows into a
# protocol-typed slot: annotated variables, function returns, and field
# writes accept any instance satisfying the protocol.
# expect: ok
from typing import Protocol

class Shape(Protocol):
    area: int

    def scale(self, factor: int) -> int:
        return 0

class Square:
    area: int

    def __init__(self, side: int) -> None:
        self.area = side * side

    def scale(self, factor: int) -> int:
        return self.area * factor

def make() -> Shape:
    return Square(3)

item: Shape = make()
print(item.area)
