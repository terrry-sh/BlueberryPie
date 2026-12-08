# expect: AP2104
# M15: a class cannot use itself as a base.
class A(A, Protocol):
    x: int
