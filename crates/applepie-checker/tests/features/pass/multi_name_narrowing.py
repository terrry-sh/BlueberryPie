# Feature: Narrowing several names across a chain (ok)
# Each none-test refines only its own name, and later arms inherit every
# earlier condition's false side: after `a == None` returns, both `elif`
# and the fall-through see `a` as plain `int`.
# expect: ok
def label(a: int | None, b: int | None) -> int:
    if a == None:
        return 0
    elif b == None:
        return a
    return a + b

print(label(None, 1), label(2, None), label(3, 4))
