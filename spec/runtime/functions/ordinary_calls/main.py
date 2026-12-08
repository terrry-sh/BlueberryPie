from typing import Callable

def factorial(n: int) -> int:
    if n < 2:
        return 1
    return n * factorial(n - 1)

def first() -> None:
    print('fallthrough')

saved: Callable[[int], int] = factorial
print(saved(5), (lambda x: x + 3)(4))
print(first())
def factorial(n: int) -> int:
    return n + 10
print(saved(3), factorial(3))
