# expect: ok
# M15: the unifier binds dict slots and recurses into method return
# lists — `dict[str, T]` and `list[T]` conditionally satisfy their int
# counterparts through one shared binding of T.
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

r: Registry = Reg({"a": 1})
vals: list[int] = r.bulk(["a"])
