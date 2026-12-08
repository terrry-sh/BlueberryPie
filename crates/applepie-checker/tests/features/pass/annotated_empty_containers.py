# Feature: Annotated empty containers
# An empty list or dict is fine when its element/key/value types are declared
# explicitly; mutation through `push`/`pop` then checks against them.
# expect: ok
xs: list[int] = []
table: dict[str, int] = {}
push(xs, 1)
print(len(xs), len(table))
