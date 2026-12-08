# Feature: None identity checks refine optional values.
# expect: ok
x: int | None = None
if x is None:
    x = 1
if x is not None:
    print(x + 1)
