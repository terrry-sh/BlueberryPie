# Feature: None narrowing through `not` (ok)
# A `not` flips which side of the test a branch sees, so `if not v == None`
# refines exactly like `if v != None`.
# expect: ok
def f(v: int | None) -> int:
    if not v == None:
        return v
    return 0

print(f(None), f(3))
