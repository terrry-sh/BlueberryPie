# Feature: Forward class references (ok)
# Classes are collected before any signature, so a function may be annotated
# with — and instantiate — a class declared later in the file.
# expect: ok
def make() -> Point:
    return Point(3)

class Point:
    x: int

    def __init__(self, x: int) -> None:
        self.x = x

p = make()
print(p.x)
