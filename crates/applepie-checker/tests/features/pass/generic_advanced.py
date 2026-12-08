# Feature: PEP 695 bounds, constraints, defaults, and inferred variance
# expect: ok
def numeric[T: float](value: T) -> T:
    return value

class Producer[T]:
    def get(self) -> T:
        return self.get()

class Box[T = int]:
    item: T

    def __init__(self, item: T) -> None:
        self.item = item

n: int = numeric(1)
b: Box = Box(1)

def widen(p: Producer[int]) -> Producer[int | str]:
    return p
