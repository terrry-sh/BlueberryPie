# expect: AP2010
# M15: structural assignability runs over the flattened table — a class
# implementing only the base level fails at a derived-protocol slot.
class Readable(Protocol):
    def read(self) -> int:
        return 0

class Seekable(Readable, Protocol):
    def seek(self, pos: int) -> None:
        return None

class Half:
    def read(self) -> int:
        return 0

h: Seekable = Half()
