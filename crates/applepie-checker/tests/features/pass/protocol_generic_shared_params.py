# expect: ok
# M14+M15: base arguments resolve in the derived protocol's scope, so a
# generic protocol extending another shares its parameter — inherited and
# own members re-express themselves in `Seq[U]`'s terms, and the concrete
# implementor satisfies the flattened set under substitution.
class Container[T](Protocol):
    item: T

    def get(self) -> T:
        return self.item

class Seq[U](Container[U], Protocol):
    def len(self) -> int:
        return 0

class IntSeq(Seq[int]):
    item: int

    def __init__(self, item: int) -> None:
        self.item = item

    def get(self) -> int:
        return self.item

    def len(self) -> int:
        return 0

s: Seq[int] = IntSeq(4)
print(s.get() + s.len())
