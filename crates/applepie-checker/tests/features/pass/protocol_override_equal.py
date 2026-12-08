# expect: ok
# M15: a derived protocol may redeclare an inherited member with an equal
# type; only incompatible refinements are rejected.
class Readable(Protocol):
    def read(self) -> int:
        return 0

class Again(Readable, Protocol):
    def read(self) -> int:
        return 0

class Src:
    def read(self) -> int:
        return 0

a: Again = Src()
n: int = a.read()
