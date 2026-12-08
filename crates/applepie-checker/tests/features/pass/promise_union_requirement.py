# expect: ok
# M15: a union requirement binds a parameter wholesale — `item: T`
# conditionally satisfies `item: int | None`, and instantiations whose
# arguments land inside the union flow into its slots.
class Maybe(Protocol):
    item: int | None

class C[T](Maybe):
    item: T

    def __init__(self, item: T) -> None:
        self.item = item

cm: C[int | None] = C(None)
m: Maybe = cm
n: int | None = m.item
