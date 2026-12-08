# expect: ok
# M13: call-site inference binds type parameters in dict slots too — both
# parameters of `value_of[K, V]` solve independently from one argument.
def value_of[K, V](d: dict[K, V], k: K) -> V:
    return d[k]

ages: dict[str, int] = {"ana": 3}
n: int = value_of(ages, "ana")
s: str = value_of({"a": "b"}, "a")
print(n, s)
