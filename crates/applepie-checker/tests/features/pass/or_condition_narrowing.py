# Feature: None narrowing through or-guards (ok)
# When an `or` of none-tests guards an early return, every disjunct is false
# on the fall-through path: both names are refined afterwards.
# expect: ok
def f(a: int | None, b: int | None) -> int:
    if a == None or b == None:
        return 0
    return a + b

print(f(None, 1), f(2, None), f(3, 4))
