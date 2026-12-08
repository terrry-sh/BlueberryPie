from dataclasses import dataclass, field, InitVar, KW_ONLY

calls: list[int] = []
def make() -> list[int]:
    calls.append(1)
    print('factory', len(calls))
    return []

@dataclass
class Record:
    seed: InitVar[int]
    value: int = field(init=False, default=2)
    hidden: list[int] = field(init=False, default_factory=make)
    _: KW_ONLY
    items: list[int] = field(default_factory=make)
    def __post_init__(self, seed: int) -> None:
        print('post', seed, len(calls))
        self.value = seed

first = Record(4)
second = Record(6, items=[8])
first.hidden.append(1)
print(first, second)
print(Record.__match_args__)

@dataclass(slots=True)
class Slotted:
    count: int = field(init=False, default=7)

print(Slotted(), Slotted.__slots__)
