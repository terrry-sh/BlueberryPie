from typing import NamedTuple as NT, TypedDict as TD, ClassVar as CV
from dataclasses import dataclass as record, field as data_field
from enum import Enum as Choice
class Pair(NT):
    left: int
    right: int = 2
class Row(TD):
    x: int
@record
class Item:
    category: CV[int] = 9
    value: int = data_field(default=3)
class Color(Choice):
    RED: int = 1
print(Pair(1), Row(x=4), Item().value, Item.category, Color.RED)
