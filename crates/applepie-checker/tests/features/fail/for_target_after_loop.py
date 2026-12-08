# Feature: Reading a for-target after the loop (rejected)
# The loop may run zero times on an empty iterable, so the loop variable is
# not definitely assigned afterwards — same lattice as while loops.
# expect: AP2002
def f(xs: list[int]) -> int:
    for x in xs:
        print(x)
    return x
