# Feature: None narrowing (ok)
# `if v == None` / `if v != None` refines a union-typed variable inside the
# matching branch, and the refinement survives past the statement: branch
# assignments and always-exiting branches are accounted for.
# expect: ok
def fill(v: int | None) -> int:
    if v == None:
        v = 0
    return v

def unwrap(v: int | None) -> int:
    if v == None:
        return 0
    return v

def passthrough(v: int | None) -> int:
    if v != None:
        return v
    return 7

print(fill(None), unwrap(4), passthrough(9))
