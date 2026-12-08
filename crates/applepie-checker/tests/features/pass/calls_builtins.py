# Feature: Function calls and builtins
# Typed user functions, the variadic `print`, and the builtin helpers `len`,
# `push`, `pop`, `has`, `get`, and `keys` are part of the checked surface.
# expect: ok
def add(x: int, y: int) -> int:
    return x + y

total: int = add(1, 2)
print("sum", total)

xs: list[int] = [1, 2, 3]
print(len(xs))
push(xs, 4)
print(pop(xs))

scores: dict[str, int] = {"alice": 90}
print(has(scores, "alice"))
print(get(scores, "alice"))
