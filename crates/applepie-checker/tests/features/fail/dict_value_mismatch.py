# Feature: Dict value-type mismatch (rejected)
# A dict literal assigned to dict[K, V] must have keys K and values V.
# expect: AP2010
d: dict[str, int] = {"a": "b"}
