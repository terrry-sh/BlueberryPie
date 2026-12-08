from dataclasses import dataclass

@dataclass(slots=True)
class Item:
    value: int

item = Item(3)
print(item.value)
