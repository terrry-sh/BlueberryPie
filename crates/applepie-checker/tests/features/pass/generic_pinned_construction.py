# expect: ok
# M13: when an assignment's expected type is a generic instance, the
# expected arguments pin the construction before its arguments are checked —
# uninformative arguments like `None` bind nothing but stay valid.
class Box[T]:
    value: T

    def __init__(self, value: T) -> None:
        self.value = value

m: Box[int | None] = Box(None)
v: int | None = m.value

def refresh(b: Box[int]) -> Box[int]:
    b = Box(2)
    return b
