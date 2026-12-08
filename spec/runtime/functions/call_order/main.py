from typing import Callable

def mark(value: int) -> int:
    print(value)
    return value

def combine(a: int, b: int) -> int:
    return a + b

def choose() -> Callable[[int, int], int]:
    print('callee')
    return combine

print(choose()(mark(1), mark(2)))
print(combine(b=mark(4), a=mark(3)))

def remember(value: int, saved: list[int] = []) -> list[int]:
    saved.append(value)
    return saved

print(remember(5))
print(remember(6))

def capture(x: int) -> Callable[[], Callable[[], int]]:
    return lambda: lambda: x + 7

print(capture(10)()())

def shadow(print: Callable[[int], int]) -> int:
    return print(8)

print(shadow(mark))
