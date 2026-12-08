# expect: AP2031
# M15: the conditional promise is enforced at argument positions too, not
# just annotated assignments — and a variable binding keeps the
# instance's arguments (`c` stays `C[str]`), so the diagnostic names the
# instantiated class.
class Has(Protocol):
    item: int

class C[T](Has):
    item: T

    def __init__(self, item: T) -> None:
        self.item = item

def grab(h: Has) -> int:
    return h.item

c = C("s")
print(grab(c))
