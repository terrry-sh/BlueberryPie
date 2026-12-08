from typing import Callable

def outer(seed: int) -> Callable[[int], int]:
    cell: list[int] = [seed]
    return lambda amount: bump(cell, amount)

def bump(cell: list[int], amount: int) -> int:
    cell[0] = cell[0] + amount
    return cell[0]

first = outer(10)
second = outer(20)
print(first(2), first(3), second(1), first(4))
value: int = 7
def shadow(value: int) -> int:
    return value + 1
print(shadow(4), value)
