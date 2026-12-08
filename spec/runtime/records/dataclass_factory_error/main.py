from dataclasses import dataclass, field

def broken() -> list[int]:
    print('factory called')
    raise ValueError('factory failure')

@dataclass
class Item:
    values: list[int] = field(default_factory=broken)

try:
    Item()
except ValueError:
    print('caught factory')
print(Item([2]).values)
