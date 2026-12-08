# expect: AP2010
# M14: use-site structural assignability compares arguments invariantly on
# both sides — an IntBox never flows into a Container[str] slot.
class Container[T](Protocol):
    item: T

    def get(self) -> T:
        return self.item

class IntBox(Container[int]):
    item: int

    def __init__(self, item: int) -> None:
        self.item = item

    def get(self) -> int:
        return self.item

x: Container[str] = IntBox(1)
