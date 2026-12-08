# expect: AP2101
# M15: declaration conformance runs against the flattened table — a
# concrete implementor of a derived protocol must declare the inherited
# member too (requirements are inherited, never implementations).
class Readable(Protocol):
    def read(self) -> int:
        return 0

class Seekable(Readable, Protocol):
    def seek(self, pos: int) -> None:
        return None

class File(Seekable):
    def seek(self, pos: int) -> None:
        return None
