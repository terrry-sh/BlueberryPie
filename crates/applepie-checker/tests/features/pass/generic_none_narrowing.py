# expect: ok
# M13: None narrowing works over a generic instance union — member calls
# through the refined `Box[int]` check against the substituted signature,
# in both the `!=` and `==`-rebind directions.
class Box[T]:
    value: T

    def __init__(self, value: T) -> None:
        self.value = value

    def get(self) -> T:
        return self.value

def maybe(b: Box[int] | None) -> int:
    if b != None:
        return b.get()
    return 0

def fill(b: Box[int] | None) -> int:
    if b == None:
        b = Box(0)
    return b.get()

print(maybe(Box(1)), fill(None))
