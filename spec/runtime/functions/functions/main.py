from typing import Callable

def seed() -> int:
    print('default')
    return 2

def add(a: int, /, b: int = seed(), *, c: int = 3) -> int:
    return a + b + c

print(add(1), add(1, c=8, b=4))

def make(x: int) -> Callable[[int], int]:
    return lambda y: x + y

print(make(10)(5))
functions: list[Callable[[int], int]] = [make(20)]
print(functions[0](2))
increment: Callable[[int], int] = lambda x: x + 1
print(increment(7))

base: int = 4
def saved(value: int = base) -> int:
    return value
base = 9
print(saved())

def identity[T](value: T) -> T:
    return value
print(identity('generic'))
