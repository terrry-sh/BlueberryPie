# expect: ok
# M13: member access on a generic instance substitutes before iteration —
# a for-loop over `Box([1, 2, 3]).items` binds `int`, not a variable.
class Box[T]:
    items: list[T]

    def __init__(self, items: list[T]) -> None:
        self.items = items

total: int = 0
for n in Box([1, 2, 3]).items:
    total = total + n
print(total)
