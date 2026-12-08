# expect: AP2001
# M15: protocols are never constructed — inheritance does not change that.
class Readable(Protocol):
    def read(self) -> int:
        return 0

class Seekable(Readable, Protocol):
    def seek(self, pos: int) -> None:
        return None

s = Seekable()
