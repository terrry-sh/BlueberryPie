# Feature: Correlated facts across nested guards (rejected)
# Refinements do not correlate across nesting levels: inside
# `if not (a == None and b == None):` plus an `a != None` check, `b` is
# provably non-None, but the union is kept. Use sequential guards instead,
# which narrow each name independently.
# expect: AP2020
def g(a: int | None, b: int | None) -> int:
    if not (a == None and b == None):
        if a != None:
            return a
    return b

print(g(1, 2))
