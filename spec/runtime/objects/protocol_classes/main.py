from typing import Protocol

class Readable(Protocol):
    def read(self) -> int:
        return 0

class File(Readable):
    value: int

    def __init__(self, value: int) -> None:
        self.value = value

    def read(self) -> int:
        return self.value

f: Readable = File(8)
print(f.read())
