# expect: ok
# M15: protocols extend other protocols with an explicit `Protocol` base
# alongside them; inherited members flatten into the derived table, so use
# sites and receivers see the full requirement set.
class Readable(Protocol):
    def read(self) -> int:
        return 0

class Seekable(Readable, Protocol):
    def seek(self, pos: int) -> None:
        return None

class File:
    def read(self) -> int:
        return 0

    def seek(self, pos: int) -> None:
        return None

f: Seekable = File()
n: int = f.read()
f.seek(3)
