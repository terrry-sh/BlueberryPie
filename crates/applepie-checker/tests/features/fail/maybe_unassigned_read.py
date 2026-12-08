# Feature: Possibly-unassigned local read (rejected)
# A local assigned on only some paths cannot be read where it may be
# unassigned.
# expect: AP2002
def f(x: int) -> int:
    if x > 0:
        y = 1
    return y