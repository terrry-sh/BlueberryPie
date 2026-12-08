# expect: AP2032
from typing import Callable


def transform[T, U](items: list[T], fn: Callable[[T], U]) -> list[U]:
    output: list[U] = []
    for item in items:
        mapped: U = fn(item)
        output = output + [mapped]
    return output


def length(value: str) -> int:
    return len(value)


bad: list[int] = transform([1, 2], length)
