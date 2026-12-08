# Feature: Loop targets ignore stale narrowing (ok)
# A for-loop target is a fresh binding each iteration: an earlier branch
# refinement of the same name does not shadow the element type inside.
# expect: ok
x: int | None = 0

if x != None:
    print(x)

names: list[str] = ["a"]
for x in names:
    label: str = x
    print(label)
