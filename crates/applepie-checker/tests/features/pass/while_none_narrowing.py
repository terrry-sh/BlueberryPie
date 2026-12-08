# Feature: None narrowing in while conditions (ok)
# `while v != None:` refines the variable inside the loop body; after the
# loop the binding is back to the full union (zero iterations are possible).
# expect: ok
def drain(v: int | None) -> int:
    while v != None:
        print(v)
    return 0

def flip(v: int | None) -> int | None:
    while v != None:
        v = None
    return v

print(drain(2), flip(None))
