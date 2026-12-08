# Feature: Narrowing does not leak into function bodies (ok)
# A branch refinement applies to the statement flow it belongs to. A function
# defined after a narrowed `if` still reads its names through the real
# bindings, since it may be called before the branch runs.
# expect: ok
w: int | None = 0

if w == None:
    w = 5

def h() -> int | None:
    x: int | None = w
    return x

print(h())
