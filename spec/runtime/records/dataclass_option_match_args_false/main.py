from dataclasses import dataclass

@dataclass(match_args=False)
class Item:
    value: int

item = Item(3)
print(item.value)
