# expect: ok
from typing import Callable


def transform[T, U](items: list[T], fn: Callable[[T], U]) -> list[U]:
    output: list[U] = []
    for item in items:
        mapped: U = fn(item)
        output = output + [mapped]
    return output


def length(value: str) -> int:
    return len(value)


sizes: list[int] = transform(["a", "bbb"], length)
