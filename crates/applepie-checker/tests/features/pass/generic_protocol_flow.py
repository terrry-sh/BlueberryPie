# expect: ok
# M14: instances of classes satisfying an instantiated protocol flow into
# protocol-typed slots — structurally with or without a declared base, and a
# generic implementor may share its parameter with the base (`Pair[U]` against
# `Container[U]`).
class Container[T](Protocol):
    item: T

    def get(self) -> T:
        return self.item

class Impl:
    item: int

    def __init__(self) -> None:
        self.item = 7

    def get(self) -> int:
        return self.item

class Pair[U](Container[U]):
    item: U

    def __init__(self, item: U) -> None:
        self.item = item

    def get(self) -> U:
        return self.item

def first(c: Container[int]) -> int:
    return c.get()

a: Container[int] = Pair(1)
b: Container[int] = Impl()
n: int = first(b)
p: Container[int] = Pair(2)
q: int = p.get()
