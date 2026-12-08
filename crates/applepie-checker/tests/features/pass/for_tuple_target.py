# Feature: Checked unpacking leaves arity errors to runtime ValueError handling.
# expect: ok
pairs: list[tuple[int, int]] = [(1, 2), (3, 4)]
for a, b, c in pairs:
    print(a)
