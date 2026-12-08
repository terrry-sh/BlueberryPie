from typing import NamedTuple as NT, TypedDict as TD, ClassVar as CV
from dataclasses import dataclass
from enum import Enum

class Point(NT):
    x: int
    y: int = 5

class Row(TD):
    x: int

class NamedRow(Row):
    label: str

@dataclass
class Item:
    category: CV[int] = 7
    value: int = 3

class Color(Enum):
    RED = 1

print(Point(2).y)
print(Row(x=4)["x"])
print(NamedRow(x=6, label="ok")["label"])
print(Item().value, Item.category)
print(Color.RED)
