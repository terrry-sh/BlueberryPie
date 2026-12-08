from dataclasses import dataclass

@dataclass(eq=False)
class Item:
    value: int

item = Item(3)
print(Item(3) == Item(3))
