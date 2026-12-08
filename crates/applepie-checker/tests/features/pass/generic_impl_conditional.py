# expect: ok
# M15: a generic implementor satisfies a concrete requirement through its
# type parameter — `item: T` unifies with `item: int` at the declaration,
# and every instantiation that actually flows into a `Has` slot honors it.
class Has(Protocol):
    item: int

class C[T](Has):
    item: T

    def __init__(self, item: T) -> None:
        self.item = item

ci: C[int] = C(1)
h: Has = ci
n: int = h.item
