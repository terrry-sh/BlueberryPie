from typing import Callable


def map_values[T, U](items: list[T], fn: Callable[[T], U]) -> list[U]:
    result: list[U] = []
    for item in items:
        mapped: U = fn(item)
        result = result + [mapped]
    return result
