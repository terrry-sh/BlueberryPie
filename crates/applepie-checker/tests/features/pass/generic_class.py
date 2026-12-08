# expect: ok
# M13: a user-defined generic class declares its type parameter with PEP 695
# syntax; members are checked through the instantiated receiver.

class Box[T]:
    value: T

    def __init__(self, value: T) -> None:
        self.value = value

    def get(self) -> T:
        return self.value

b: Box[int] = Box(1)
n: int = b.get()
b.value = n + 1

c: Box[str] = Box("apple")
s: str = c.get()
