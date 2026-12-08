# expect: AP2010
# M15: the conditional promise pins nothing globally — `C[str]` is a legal
# type, but an instance fails wherever it flows into a `Has` slot.
class Has(Protocol):
    item: int

class C[T](Has):
    item: T

    def __init__(self, item: T) -> None:
        self.item = item

hs: Has = C("s")
