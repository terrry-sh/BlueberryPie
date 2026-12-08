from typing import Protocol
class Readable(Protocol):
    def read(self) -> int:
        return 0
class Empty:
    value: int = 1
print('must not execute')
reader: Readable = Empty()
