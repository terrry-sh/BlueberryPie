from dataclasses import dataclass
@dataclass(order=True, eq=False)
class Item:
    value: int
