# expect: AP2104
# M15: a duplicated base makes the inheritance graph ambiguous.
class P(Protocol):
    x: int

class Q(P, P, Protocol):
    y: int
