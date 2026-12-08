# Feature: Unknown instance member read (rejected)
# Reading p.nope requires the member to exist on the instance's class.
# expect: AP2040
class Point:
    x: int

    def __init__(self, x: int) -> None:
        self.x = x

p: Point = Point(1)
q: int = p.nope