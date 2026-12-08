# expect: AP2001
# M14: base arguments resolve with the implementor's own type parameters in
# scope — `T` names nothing here (`Scoped` declares `U`), and an unresolved
# base argument is `AP2001`, never an implicit `Any`.
class Container[T](Protocol):
    item: T

    def get(self) -> T:
        return self.item

class Scoped[U](Container[T]):
    item: int

    def get(self) -> int:
        return 0
