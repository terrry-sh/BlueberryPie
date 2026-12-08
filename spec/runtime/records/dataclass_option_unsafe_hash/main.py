from dataclasses import dataclass

@dataclass(unsafe_hash=True)
class Item:
    value: int

item = Item(3)
print(item.value)
