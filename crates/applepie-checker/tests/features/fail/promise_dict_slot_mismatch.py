# expect: AP2010
# M15: the same structural promise enforces at the slot — an
# instantiation putting str where the requirement binds int is named and
# rejected.
class Registry(Protocol):
    entries: dict[str, int]

    def bulk(self, names: list[str]) -> list[int]:
        return []

class Reg[T](Registry):
    entries: dict[str, T]

    def __init__(self, entries: dict[str, T]) -> None:
        self.entries = entries

    def bulk(self, names: list[str]) -> list[T]:
        return []

r: Registry = Reg({"a": "b"})
