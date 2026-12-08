from typing import ClassVar

class Bucket:
    shared: ClassVar[list[int]] = []
    items: list[int]
    def __init__(self, value: int) -> None:
        self.items = [value]
    def add(self, value: int) -> None:
        self.items.append(value)

first = Bucket(1)
second = Bucket(2)
first.add(3)
first.shared.append(8)
print(first.items, second.items)
print(first.shared, second.shared, Bucket.shared)
second.shared.append(9)
print(first.shared)
