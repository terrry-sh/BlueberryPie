from dataclasses import dataclass

@dataclass(frozen=True)
class Item:
    value: int

item = Item(3)

print(item.value)
