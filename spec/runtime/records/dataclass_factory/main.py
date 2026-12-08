from dataclasses import dataclass, field

counter: list[int] = []
def new_items() -> list[int]:
    counter.append(1)
    print('factory', len(counter))
    return []

@dataclass
class Basket:
    items: list[int] = field(default_factory=new_items)

first = Basket()
second = Basket()
first.items.append(7)
print(first.items, second.items, len(counter))
print(Basket([9]).items, len(counter))
