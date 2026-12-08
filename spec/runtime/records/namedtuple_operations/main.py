from typing import NamedTuple
class Point(NamedTuple):
    x: int
    y: int = 4

first = Point(2)
second = Point(x=2, y=4)
print(first, first == second, first.x, first[1])
print(first + (9,))
a, b = first
print(a, b)
