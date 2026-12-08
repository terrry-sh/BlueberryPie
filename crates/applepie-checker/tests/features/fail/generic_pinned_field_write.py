# expect: AP2031
# M13: a generic-instance field type pins construction on writes —
# `Box(None)` is absorbed against `Box[int | None]`, while a real mismatch
# reports at the call.
class Box[T]:
    value: T

    def __init__(self, value: T) -> None:
        self.value = value

class Holder:
    item: Box[int | None]

    def __init__(self, item: Box[int | None]) -> None:
        self.item = item

seed: Box[int | None] = Box(None)
h: Holder = Holder(seed)
h.item = Box(None)
h.item = Box("s")
