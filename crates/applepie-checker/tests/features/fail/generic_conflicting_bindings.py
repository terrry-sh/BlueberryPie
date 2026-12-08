# expect: AP2032
# M13: first binding wins — a second, conflicting argument marks the
# parameter ambiguous, so inference fails instead of guessing.
def both[T](a: T, b: T) -> T:
    return a

x: str = both(1, "s")
print(x)
