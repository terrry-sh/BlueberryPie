# expect: AP2011
# M13: instances of a generic class compare invariantly on their arguments:
# `Box[str]` is never assignable to `Box[int]`.
class Box[T]:
    value: T

    def __init__(self, value: T) -> None:
        self.value = value

b: Box[int] = Box(1)
c: Box[str] = Box("x")
b = c
