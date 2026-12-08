from typing import ClassVar

def seed(value: int) -> int:
    print('class default', value)
    return value

class First:
    shared: ClassVar[int] = seed(1)
    value: int
    def __init__(self, value: int) -> None:
        self.value = value

class Second:
    shared: ClassVar[int] = seed(2)

left = First(3)
right = First(4)
print(First.shared, Second.shared, left.value, right.value)
left.value = 9
print(right.value, left.value)
