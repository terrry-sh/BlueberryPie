# upstream: narrowing_typeguard.py
# adapted existing behavior only
# Feature: None narrowing through compound conditions (ok)
# An `and` chain refines every conjunct: later conjuncts and the branch body
# both see the non-None side established by earlier none-tests.
# expect: ok
def f(v: int | None) -> int:
    if v != None and v > 0:
        return v
    return 0

def g(v: int | None, w: int | None) -> int:
    if v != None and w != None:
        return v + w
    return 0

print(f(None), f(2), g(1, 2), g(None, 2))
