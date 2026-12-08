# Feature: Homogeneous sets and loop control.
# expect: ok
from typing import Set

values: set[int] = {1, 2, 3}
copy: Set[int] = values.copy()
empty: set[int] = set()
values.add(4)
values.update([5, 6])
values.discard(2)
union: set[int] = values | copy
intersection: set[int] = values & copy
difference: set[int] = values - copy
symmetric: set[int] = values ^ copy
generated: set[int] = {value + 1 for value in values if value > 0}
contains: bool = 1 in values
size: int = len(values)


def first_positive(items: set[int]) -> int:
    for item in items:
        if item < 0:
            continue
        if item > 0:
            break
    while True:
        if size > 0:
            break
        continue
    return 1
