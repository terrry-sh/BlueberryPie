# upstream: dataclasses_slots.py
# expect: AP2040 AP2040
from dataclasses import dataclass
from typing import Literal


@dataclass(slots=True)
class Slotted:
    value: int


slots: tuple[Literal["value"]] = Slotted.__slots__
item: Slotted = Slotted(1)
item.extra = 2


@dataclass(slots=False)
class Open:
    value: int


print(Open.__slots__)
