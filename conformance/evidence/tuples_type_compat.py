# upstream: tuples_type_compat.py
# adapted existing behavior only
# Feature: Fixed-length tuples (pass)
# `tuple[A, B]` is a product: one type per position (typing spec "tuples").
# Constant indices yield their member's type, iteration yields the union,
# concatenation extends the product. The variadic spelling `tuple[X, ...]`
# is an immutable sequence: covariant in X and compatible with any fixed
# tuple it admits.
# expect: ok
from typing import Literal


def describe(pair: tuple[int, str]) -> str:
    n: int = pair[0]
    s: str = pair[1]
    return s


def total(values: tuple[int, ...]) -> int:
    acc: int = 0
    for v in values:
        acc = acc + v
    return acc


pair: tuple[int, str] = (7, "seven")
n: int = pair[0]
s: str = pair[1]
joined: tuple[int, str, bool] = pair + (True,)
flag: bool = joined[2]
known: bool = 7 in pair
lit_pair: tuple[Literal[1], Literal["a"]] = (1, "a")
widened: tuple[int, str] = lit_pair
