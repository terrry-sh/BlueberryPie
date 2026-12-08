# expect: ok
# M14: writes through an instantiated protocol receiver substitute the
# receiver's arguments — `b.item = 5` checks against the field's `int`
# through `Container[int]`.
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

b: Container[int] = IntBox(1)
b.item = 5
