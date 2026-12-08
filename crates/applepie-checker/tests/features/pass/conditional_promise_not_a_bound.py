# expect: ok
# M15: the conditional promise pins nothing globally — instantiations of
# a conditionally-conforming class are unrestricted, so `C[int | None]`
# is a legal type even though its base promised `item: int`. Only flow
# into a `Has` slot is judged (see conditional_promise_slot_none).
class Has(Protocol):
    item: int

class C[T](Has):
    item: T

    def __init__(self, item: T) -> None:
        self.item = item

c: C[int | None] = C(None)
