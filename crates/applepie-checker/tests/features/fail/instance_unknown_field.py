# Feature: Unknown instance field write (rejected)
# Writing p.missing requires the field to exist on the instance's class.
# expect: AP2040
class Point:
    x: int

    def __init__(self, x: int) -> None:
        self.x = x

p: Point = Point(1)
p.missing = 5