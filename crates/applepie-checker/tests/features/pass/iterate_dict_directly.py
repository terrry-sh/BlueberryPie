# Feature: Iterating a dict directly (ok)
# `for k in d:` iterates the dict's keys; `k` is bound to the key type of
# the declared dict type.
# expect: ok
d: dict[str, int] = {"a": 1, "b": 2}
for k in d:
    label: str = "key:" + k
    print(label)

for k in keys(d):
    print(k)
