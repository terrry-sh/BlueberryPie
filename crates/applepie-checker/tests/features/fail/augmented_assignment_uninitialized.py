# Feature: An augmented assignment reads its target before writing it.
# expect: AP2002
def f() -> int:
    value += 1
    return value
