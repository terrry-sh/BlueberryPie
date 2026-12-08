from typing import TypedDict
class Pair(TypedDict):
    x: int
    y: int

def mark(value: int) -> int:
    print('arg', value)
    return value

def combine(*, x: int, y: int) -> int:
    return x * 10 + y
value: Pair = {'x': mark(1), 'y': mark(2)}
print(combine(**value))
