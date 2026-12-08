# Feature: Method calls on self (ok)
# `self.method(args)` resolves against the class's method table (M11);
# previously this was a parse error.
# expect: ok
class Rect:
    w: int
    h: int

    def __init__(self, w: int, h: int) -> None:
        self.w = w
        self.h = h

    def area(self) -> int:
        return self.w * self.h

    def big(self) -> bool:
        return self.area() > 10