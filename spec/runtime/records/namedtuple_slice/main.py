from typing import NamedTuple
class Point(NamedTuple):
    x: int
    y: int
point = Point(2, 3)
print(point[:], point[::-1])
