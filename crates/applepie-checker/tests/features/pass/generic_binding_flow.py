# expect: ok
# M13: a variable binding keeps a generic function's parameters, so the
# call through the binding solves `T` from its arguments exactly like a
# direct call.
def first[T](xs: list[T]) -> T:
    return xs[0]

g = first
s: str = g(["a", "b"])
print(s)
