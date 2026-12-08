# expect: ok
# M13: field and method types substitute through the receiver — `get` yields
# `str` through a `Box[str]`, and the same method yields `int` through a
# `Box[int]`.

class Box[T]:
    value: T

    def __init__(self, value: T) -> None:
        self.value = value

    def get(self) -> T:
        return self.value

bs: Box[str] = Box("x")
bi: Box[int] = Box(7)
s: str = bs.get() + "!"
n: int = bi.get() * 2
bs.value = s
bi.value = n
