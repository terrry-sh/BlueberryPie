from typing import Protocol, TypeIs, runtime_checkable


class Parent:
    pass


class Other:
    pass


class HasFirst(Protocol):
    first: int


@runtime_checkable
class HasBoth(HasFirst, Protocol):
    def count(self) -> int:
        return 0


class Complete:
    first: int

    def __init__(self) -> None:
        self.first = 2

    def count(self) -> int:
        return self.first


class Partial:
    def count(self) -> int:
        return 1


def is_text(value: int | str) -> TypeIs[str]:
    return isinstance(value, str)


def measure(value: int | str) -> int:
    if is_text(value):
        return len(value)
    return value


print(isinstance(Parent(), Parent), isinstance(Parent(), Other))
print(isinstance("é", (int, str)), isinstance(True, int))
print(measure("éx"), measure(4))
print(isinstance(Complete(), HasBoth), isinstance(Partial(), HasBoth))
