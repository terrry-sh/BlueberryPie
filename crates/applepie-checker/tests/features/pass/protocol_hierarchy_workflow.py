# expect: ok
# M13+M14+M15 combined: a protocol hierarchy (Readable → Seekable), a
# generic protocol receiving a generic instance (Holder[int] = Box(7)), a
# conditional-promise implementor flowing into its base slot (C[int] into
# Has), and None narrowing over a derived-protocol union — one program.
class Readable(Protocol):
    def read(self) -> int:
        return 0

class Seekable(Readable, Protocol):
    def seek(self, pos: int) -> None:
        return None

class Holder[T](Protocol):
    value: T

    def get(self) -> T:
        return self.value

class Has(Protocol):
    item: int

class C[T](Has):
    item: T

    def __init__(self, item: T) -> None:
        self.item = item

class Box[T]:
    value: T

    def __init__(self, value: T) -> None:
        self.value = value

    def get(self) -> T:
        return self.value

class File:
    def read(self) -> int:
        return 0

    def seek(self, pos: int) -> None:
        return None

def drain(f: Seekable | None) -> int:
    if f != None:
        f.seek(0)
        return f.read()
    return 0

stream: Seekable = File()
held: Holder[int] = Box(7)
promised: Has = C(3)
total: int = drain(stream) + held.get() + promised.item
print(total)
