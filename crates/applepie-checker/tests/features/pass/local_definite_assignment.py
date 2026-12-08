# Feature: Definitely assigned locals (ok)
# Locals assigned before a branch or loop are definitely assigned on every
# path afterwards.
# expect: ok
def f(x: int) -> int:
    y = 1
    if x > 0:
        y = y + 1
    return y

def g(x: int) -> int:
    acc = 0
    for n in [1, 2, 3]:
        acc = acc + n
    return acc