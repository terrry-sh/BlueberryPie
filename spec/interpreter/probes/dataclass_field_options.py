from dataclasses import dataclass, field
@dataclass
class Item:
    value: int = field(repr=False)
