from dataclasses import dataclass, field

@dataclass
class Item:
    name: str
    count: int = field(init=False, default=3)

left = Item('a')
right = Item('b')
print(left, right)
left.count = 5
print(left.count, right.count)
