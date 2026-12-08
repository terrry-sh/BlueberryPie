from dataclasses import dataclass

@dataclass()
class Item:
    value: int
    label: str = "ok"

item: Item = Item(4)
print(item, item.label)
