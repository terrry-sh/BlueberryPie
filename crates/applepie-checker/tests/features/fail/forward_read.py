# Feature: Read before any assignment (rejected)
# Reading a local before any assignment in the scope is a definite-assignment
# violation even if it is assigned later.
# expect: AP2002
def f(x: int) -> int:
    print(y)
    y = 1
    return y