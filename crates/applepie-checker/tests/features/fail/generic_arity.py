# expect: AP1009 AP1009
# M13: user generics must be instantiated with exactly the declared number of
# type parameters — bare `Box` and wrong-arity `Map[int]` are rejected.
class Box[T]:
    value: T

class Map[K, V]:
    key: K

b: Box = None
m: Map[int] = None
