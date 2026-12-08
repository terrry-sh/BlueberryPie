# expect: AP2001
# M14: protocols are never constructed — a parameterized callee does not
# change that.
class Container[T](Protocol):
    item: T

c = Container(1)
