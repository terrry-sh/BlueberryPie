# Feature: Member access on an Optional (rejected)
# There is no `None` narrowing yet: an attribute read through a `T | None`
# would crash on the absent path, so it is rejected instead of guessed.
# expect: AP2001
class C:
    v: int

def f(flag: bool) -> C | None:
    if flag:
        return C()
    return None

c: C | None = f(True)
print(c.v)
