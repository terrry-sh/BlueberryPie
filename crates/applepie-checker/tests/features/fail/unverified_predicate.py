# Feature: a TypeIs annotation cannot prove an arbitrary predicate body.
# expect: AP1014

from typing import TypeIs


def is_int(value: int | str) -> TypeIs[int]:
    return True
