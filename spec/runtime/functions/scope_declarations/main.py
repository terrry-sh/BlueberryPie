from typing import Callable

global_value: int = 1

def make(start: int) -> Callable[[], int]:
    value: int = start
    def middle() -> Callable[[], int]:
        def tick() -> int:
            nonlocal value
            global global_value
            value += 1
            global_value += 10
            return value + global_value
        return tick
    return middle()

first = make(2)
second = make(100)
print(first(), first(), second(), global_value)

number: int = 7
def outer() -> Callable[[], int]:
    number: int = 9
    def read() -> int:
        global number
        return number
    return read
print(outer()())
