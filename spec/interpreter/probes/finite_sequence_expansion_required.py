from typing import NamedTuple
class Pair(NamedTuple):
    x: int
    y: int
def add(x: int, y: int) -> int:
    return x + y
print(add(*Pair(1, 2)))
