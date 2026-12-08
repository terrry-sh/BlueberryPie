# Feature: Variadic tuple compatibility (pass)
# `tuple[X, ...]` is an immutable sequence of arbitrary length (typing spec
# "tuples"): covariant in X, and compatible with any fixed tuple whose every
# position it admits. It stays distinct from `list`.
# expect: ok


def take_fixed(t1: tuple[int]) -> None:
    wide: tuple[int, ...] = t1
    wider: tuple[float, ...] = t1
    n: int = wide[0]
    for v in wide:
        n = n + v
