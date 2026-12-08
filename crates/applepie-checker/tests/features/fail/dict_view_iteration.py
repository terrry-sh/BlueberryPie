# Feature: Iterating dict views (fail)
# Iteration over a container is bound for `list[T]` iterables (and dicts
# directly); `.keys()`/`.values()` view objects have no checked type.
# expect: AP2001
d: dict[str, int] = {"a": 1}
for k in d.keys():
    print(k)
