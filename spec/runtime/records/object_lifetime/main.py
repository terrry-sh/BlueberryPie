from typing import Callable
class Cell:
    value: int
    links: list[Cell]
    def __init__(self, value: int) -> None:
        self.value = value
        self.links = []
    def get(self) -> int:
        return self.value

first = Cell(4)
second = Cell(5)
first.links.append(second)
second.links.append(first)
saved: Callable[[], int] = first.get
for value in [1, 2, 3, 4, 5]:
    garbage = [Cell(value), Cell(value + 1)]
print(saved(), first.links[0].get(), second.links[0].get())
