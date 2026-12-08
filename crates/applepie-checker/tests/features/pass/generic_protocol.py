# expect: ok
# M14: a user-defined generic protocol declares its type parameter with PEP 695
# syntax; concrete classes derive from instantiated bases and member access
# through an instantiated protocol receiver substitutes the argument.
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
n: int = b.get()
