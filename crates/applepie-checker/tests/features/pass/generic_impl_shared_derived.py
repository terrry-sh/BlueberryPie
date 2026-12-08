# expect: ok
# M14+M15: a generic implementor may derive from a shared-parameter
# derived protocol — base arguments resolve in its own scope two levels
# deep (`Seq[V]` flattens to `item: V`, `get() -> V`, `len() -> int`), and
# instances flow into derived-protocol slots under substitution.
class Container[T](Protocol):
    item: T

    def get(self) -> T:
        return self.item

class Seq[U](Container[U], Protocol):
    def len(self) -> int:
        return 0

class StrSeq[V](Seq[V]):
    item: V

    def __init__(self, item: V) -> None:
        self.item = item

    def get(self) -> V:
        return self.item

    def len(self) -> int:
        return 0

s: Seq[str] = StrSeq("x")
n: int = s.len()
w: str = s.get()
print(n, w)
