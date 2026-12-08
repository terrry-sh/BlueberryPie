from dataclasses import dataclass

@dataclass(order=True)
class Item:
    value: int

item = Item(3)
print(Item(2) < Item(3), Item(3) >= Item(2))
