# expect: AP2010
# M15: the other half of the promise — `C[None]` exists but does not
# satisfy `Has`, and the slot rejects the instantiation by name.
class Has(Protocol):
    item: int

class C[T](Has):
    item: T

    def __init__(self, item: T) -> None:
        self.item = item

x: Has = C(None)
