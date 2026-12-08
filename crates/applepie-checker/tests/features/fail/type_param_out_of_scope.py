# expect: AP2001
# M13: type parameters scope to their declaring class or function — using
# another class's parameter outside it never resolves.
class Box[T]:
    value: T

x: T = 5
