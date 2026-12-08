# Feature: Unknown-shape call argument expansion
# Fixed tuples are expanded exactly. An ordinary dict has no statically
# authoritative key set and therefore remains an AP1013 failure.
# expect: AP1013
def add(a: int, b: int) -> int:
    return a + b

args = (1, 2)
print(add(*args))
named = {"a": 1, "b": 2}
print(add(**named))
