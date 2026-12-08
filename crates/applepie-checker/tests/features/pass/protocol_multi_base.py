# expect: ok
# M15: a protocol may compose several protocol bases, and a concrete class
# satisfies the union by declaring every member of the flattened table.
class Small(Protocol):
    tag: int

class Big(Protocol):
    name: str

class Multi(Small, Big, Protocol):
    extra: bool

class Impl(Multi):
    tag: int
    name: str
    extra: bool

m: Multi = Impl()
t: int = m.tag + (1 if m.extra else 0)
s: str = m.name
