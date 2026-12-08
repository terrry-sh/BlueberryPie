# Feature: Variadic/fixed tuple element mismatch (fail)
# `tuple[X, ...]` admits a fixed tuple only when every position is
# compatible with X (typing spec "tuples" covariance).
# expect: AP2010


def f(t1: tuple[int]) -> None:
    bad: tuple[str, ...] = t1
    return None
