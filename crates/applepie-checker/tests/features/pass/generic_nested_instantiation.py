# expect: ok
# M13: nested instantiation substitutes through member chains
# (`Box[Box[int]].get()` is `Box[int]`), and user aliases capture
# instantiations.
class Box[T]:
    value: T

    def __init__(self, value: T) -> None:
        self.value = value

    def get(self) -> T:
        return self.value

b: Box[Box[int]] = Box(Box(1))
n: int = b.get().get()
BInt = Box[int]
bi: BInt = Box(2)
i: int = bi.get()
print(n, i)
