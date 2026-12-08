# expect: AP2102
# M15: a derived protocol may redeclare an inherited member only with an
# equal type; an incompatible refinement is rejected at the derived class.
class Readable(Protocol):
    def read(self) -> int:
        return 0

class BadSeek(Readable, Protocol):
    def read(self) -> str:
        return ""
