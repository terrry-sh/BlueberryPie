# expect: AP2104
# M15: a cycle among protocol bases is an invalid inheritance graph.
class A(B, Protocol):
    x: int

class B(A, Protocol):
    y: int
