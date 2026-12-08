# Feature: Typed builtin helpers
# The builtin calls are typed against the runtime: `pop` yields the list's
# element type, `keys` yields `list[K]`, `get` yields `V | None` (missing
# key), `len` accepts str/list/dict, and `push`/`has` check their operands.
# expect: ok
xs: list[int] = [1, 2]
top: int = pop(xs)
push(xs, top + 1)

d: dict[str, int] = {"a": 1}
ks: list[str] = keys(d)
maybe: int | None = get(d, "a")
count: int = len(xs) + len("abc") + len(d)
present: bool = has(xs, 1) or has(d, "a")
print(ks[0], count, present)
