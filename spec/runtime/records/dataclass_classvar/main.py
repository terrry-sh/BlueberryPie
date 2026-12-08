from dataclasses import dataclass
from typing import ClassVar

@dataclass
class Item:
    kind: ClassVar[int] = 7
    name: str
    count: int = 2

first = Item('a')
second = Item(name='a', count=2)
print(first, first == second, Item.kind)
first.count = 3
print(first, second)
