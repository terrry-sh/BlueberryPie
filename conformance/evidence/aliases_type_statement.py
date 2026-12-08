# upstream: aliases_type_statement.py
# adapted existing behavior only
# Feature: PEP 695 aliases and class objects (ok)
# expect: ok
type Pair[T] = tuple[T, T]

class Item:
    value: int

    def __init__(self, value: int) -> None:
        self.value = value

p: Pair[int] = (1, 2)
factory: type[Item] = Item
item: Item = factory(p[0])
