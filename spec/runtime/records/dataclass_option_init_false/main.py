from dataclasses import dataclass

@dataclass(init=False)
class Item:
    value: int = 3

print(Item().value)
