# Feature: typing.Self (pass)
# Inside a class body, `Self` is the enclosing class instantiated with the
# class's own type parameters (typing spec "special types"). Through an
# instantiated receiver it substitutes like any other member reference, so
# chaining preserves the arguments.
# expect: ok
from typing import Self


class Counter:
    value: int

    def __init__(self, v: int) -> None:
        self.value = v

    def bump(self) -> Self:
        self.value = self.value + 1
        return self


class Box[T]:
    item: T

    def __init__(self, item: T) -> None:
        self.item = item

    def put(self, item: T) -> Self:
        self.item = item
        return self


c: Counter = Counter(1).bump().bump()
n: int = c.value

b: Box[int] = Box(1).put(2)
s: str = Box("a").put("b").item
