# expect: ok
# M15: the conditional-promise unifier recurses through container slots —
# `items: list[T]` conditionally satisfies `items: list[int]`, binding T
# structurally rather than by top-level equality.
class Rows(Protocol):
    items: list[int]

class Grid[T](Rows):
    items: list[T]

    def __init__(self, items: list[T]) -> None:
        self.items = items

g: Grid[int] = Grid([1, 2])
r: Rows = g
t: int = r.items[0]
