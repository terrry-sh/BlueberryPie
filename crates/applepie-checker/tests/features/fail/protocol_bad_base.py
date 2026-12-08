# expect: AP1001
# M15: a protocol's other bases must themselves be protocols; deriving from
# a concrete class stays subset-forbidden.
class C:
    x: int

class P(C, Protocol):
    y: int
