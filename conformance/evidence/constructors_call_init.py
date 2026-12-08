# upstream: constructors_call_init.py
# adapted existing behavior only
# Feature: Class instantiation (ok)
# `C(args)` constructs an instance; arguments are checked against `__init__`
# (self excluded). The instance's type is the class.
# expect: ok
class Point:
    x: int
    y: int

    def __init__(self, x: int, y: int) -> None:
        self.x = x
        self.y = y

    def magnitude_sq(self) -> int:
        return self.x * self.x + self.y * self.y

p: Point = Point(1, 2)
print(p.magnitude_sq())