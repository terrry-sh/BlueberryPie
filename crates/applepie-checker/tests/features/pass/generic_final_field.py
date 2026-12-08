# expect: ok
# M13: a `Final[T]` field substitutes through an instantiated receiver,
# so reads through `Box[int]` see `int`; the write protection stays.
from typing import Final

class Box[T]:
    pinned: Final[T]

    def __init__(self, value: T) -> None:
        self.pinned = value

def read(b: Box[int]) -> int:
    return b.pinned

print(read(Box(1)))
