from dataclasses import dataclass

@dataclass(frozen=True)
class Frozen:
    value: int

item = Frozen(3)
print(item.value)
item.__setattr__('value', 9)
