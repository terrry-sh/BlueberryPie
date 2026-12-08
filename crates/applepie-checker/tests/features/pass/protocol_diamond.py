# expect: ok
# M15: diamond-shaped protocol inheritance merges shared ancestors
# idempotently; the concrete implementor declares every flattened member.
class Base(Protocol):
    tag: int

class Mid1(Base, Protocol):
    a: int

class Mid2(Base, Protocol):
    b: int

class Top(Mid1, Mid2, Protocol):
    c: bool

class Impl(Top):
    tag: int
    a: int
    b: int
    c: bool

t: Top = Impl()
print(t.tag + t.a + t.b, t.c)
