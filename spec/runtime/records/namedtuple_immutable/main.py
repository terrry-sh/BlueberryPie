from typing import NamedTuple
class Point(NamedTuple):
    x: int
print('must not execute')
point = Point(1)
point.x = 2
