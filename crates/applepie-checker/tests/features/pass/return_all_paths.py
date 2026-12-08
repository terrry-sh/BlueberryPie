# Feature: All-paths returns (ok)
# A declared non-None function that returns on every path satisfies the
# missing-return-path check.
# expect: ok
def sign(x: int) -> str:
    if x > 0:
        return "pos"
    elif x < 0:
        return "neg"
    else:
        return "zero"

def early(x: int) -> int:
    if x < 0:
        return -x
    return x