from typing import Callable
class Counter:
    value: int
    def __init__(self, value: int) -> None:
        self.value = value
    def add(self, amount: int = 1, *, scale: int = 1) -> int:
        self.value = self.value + amount * scale
        return self.value

def receiver(value: Counter) -> Counter:
    print('receiver')
    return value

def dispatch(callback: Callable[[int], int]) -> int:
    return callback(3)

counter = Counter(2)
saved = receiver(counter).add
print(saved(), saved(scale=2, amount=3))
print(dispatch(saved), counter.value)
