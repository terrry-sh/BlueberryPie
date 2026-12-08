from typing import NamedTuple
class Point(NamedTuple):
    x: int
    y: int
point = Point(2, 3)
for value in point:
    print(value)
