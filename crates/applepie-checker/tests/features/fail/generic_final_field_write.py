# expect: AP2041
# M13: substitution does not weaken `Final` — a `Final[T]` field read
# through `Box[int]` still rejects writes outside `__init__`.
from typing import Final

class Box[T]:
    pinned: Final[T]

    def __init__(self, value: T) -> None:
        self.pinned = value

def bump(b: Box[int]) -> int:
    b.pinned = 2
    return 0

print(bump(Box(1)))
