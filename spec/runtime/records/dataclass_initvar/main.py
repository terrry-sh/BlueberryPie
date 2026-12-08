from dataclasses import dataclass, InitVar, field

@dataclass
class Account:
    seed: InitVar[int]
    value: int = field(init=False)
    def __post_init__(self, seed: int) -> None:
        self.value = seed * 2

item = Account(4)
print(item.value, item)
