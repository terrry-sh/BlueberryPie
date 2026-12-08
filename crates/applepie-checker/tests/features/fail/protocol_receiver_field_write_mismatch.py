# expect: AP2203
# M14: the substituted field type guards protocol-receiver writes — a str
# never assigns into `Container[int].item`.
class Container[T](Protocol):
    item: T

    def get(self) -> T:
        return self.item

class IntBox(Container[int]):
    item: int

    def __init__(self, item: int) -> None:
        self.item = item

    def get(self) -> int:
        return self.item

b: Container[int] = IntBox(1)
b.item = "s"
