# expect: ok
# M14+M15: annotations may reference a derived generic protocol before it
# is declared — collection registers every class first and flattening
# runs after, so `Seq[int]` resolves in a signature above its definition.
def take(s: Seq[int]) -> int:
    return s.len()

class Container[T](Protocol):
    item: T

class Seq[U](Container[U], Protocol):
    def len(self) -> int:
        return 0

class IntSeq(Seq[int]):
    item: int

    def __init__(self, item: int) -> None:
        self.item = item

    def len(self) -> int:
        return 0

n = take(IntSeq(4))
print(n)
