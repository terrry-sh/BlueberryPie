# Feature: A later operand may be skipped by a false earlier comparison.
# expect: AP2002
def f() -> int:
    if 2 < 1 < (answer := 3):
        pass
    return answer
