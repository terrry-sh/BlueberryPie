from dataclasses import dataclass

@dataclass(repr=False)
class Item:
    value: int

item = Item(3)
print(item.value)
