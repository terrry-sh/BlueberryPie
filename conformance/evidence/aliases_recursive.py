# upstream: aliases_recursive.py
# adapted existing behavior only
# Feature: Productive PEP 695 recursive aliases
# Recursive applications remain finite and preserve generic arguments.
# expect: ok
type Json = None | bool | int | str | list[Json] | dict[str, Json]
type Tree[T] = T | tuple[Tree[T], Tree[T]]

payload: Json = {"items": [1, None, {"ok": True}]}
tree: Tree[int] = (1, (2, 3))
