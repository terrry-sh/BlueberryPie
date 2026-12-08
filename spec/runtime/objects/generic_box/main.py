from typing import Protocol

class Readable(Protocol):
    def read(self) -> int:
        return 0

class Box[T]:
    value: T
    def __init__(self, value: T) -> None:
        self.value = value
    def get(self) -> T:
        return self.value

class Number(Readable):
    value: int
    def __init__(self, value: int) -> None:
        self.value = value
    def read(self) -> int:
        return self.value

integer: Box[int] = Box(5)
text: Box[str] = Box('ok')
reader: Readable = Number(7)
print(integer.get(), text.get(), reader.read())
