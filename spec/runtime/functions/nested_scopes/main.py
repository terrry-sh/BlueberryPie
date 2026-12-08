from typing import Callable

def counter(start: int) -> Callable[[], int]:
    value: int = start
    def next_value() -> int:
        nonlocal value
        value += 1
        return value
    return next_value

first = counter(3)
second = counter(10)
print(first(), first(), second(), first())
