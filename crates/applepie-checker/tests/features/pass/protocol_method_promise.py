# expect: ok
# M15: the conditional promise binds through method signatures too —
# `get() -> T` conditionally satisfies `get() -> int`, and every
# instantiation flowing into a `Has` slot honors it.
class Has(Protocol):
    def get(self) -> int:
        return 0

class C[T](Has):
    item: T

    def __init__(self, item: T) -> None:
        self.item = item

    def get(self) -> T:
        return self.item

ci: C[int] = C(1)
h: Has = ci
n: int = h.get()
