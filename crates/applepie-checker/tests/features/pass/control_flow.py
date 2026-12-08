# Feature: Control flow
# if/elif/else, while, and for-over-list are type-checked; a for-loop variable
# takes the iterable's element type. (`for x in range(...)` is a runtime-only
# construct, not yet in the checked subset.)
# expect: ok
def sign(x: int) -> str:
    if x > 0:
        return "pos"
    elif x < 0:
        return "neg"
    return "zero"

def count(n: int) -> int:
    i: int = 0
    while i < n:
        i = i + 1
    return i

def total(values: list[int]) -> int:
    s: int = 0
    for value in values:
        s = s + value
    return s

print(sign(-3), count(5), total([1, 2, 3]))
