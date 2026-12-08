# upstream: dataclasses_order.py
# expect: AP2050
from dataclasses import dataclass


@dataclass(order=True)
class Left:
    name: str
    rank: int


@dataclass(order=True)
class Right:
    name: str
    rank: int


left1: Left = Left("a", 1)
left2: Left = Left("b", 2)
ordered: bool = left1 < left2
equal: bool = left1 == left2
right: Right = Right("a", 1)
invalid: bool = left1 < right
