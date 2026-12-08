# expect: AP1009 AP1009
# M14: instantiated bases follow the annotation rules — a bare generic base
# omits required parameters and wrong arity is rejected (`AP1009`).
class Container[T](Protocol):
    item: T

    def get(self) -> T:
        return self.item

class Bare(Container):
    item: int

    def get(self) -> int:
        return 0

class Wide(Container[int, str]):
    item: int

    def get(self) -> int:
        return 0
