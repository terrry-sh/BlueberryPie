# expect: ok
# M13+M14+M15: recursion composes with conditional promises — a generic
# implementor's method recurses on its own instantiated type (`C[T]`),
# construction inside the body stays polymorphic in `T`, and the instance
# still flows into a `Has` slot through a variable binding.
class Has(Protocol):
    item: int

class C[T](Has):
    item: T

    def __init__(self, item: T) -> None:
        self.item = item

    def chain(self, n: int) -> C[T]:
        if n <= 0:
            return C(self.item)
        nxt: C[T] = C(self.item)
        return nxt.chain(n - 1)

def take(h: Has) -> int:
    return h.item

c = C(5).chain(3)
print(take(c), c.item)
