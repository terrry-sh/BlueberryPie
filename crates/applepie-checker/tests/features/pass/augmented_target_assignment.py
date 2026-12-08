# Feature: checked mutable fields and items admit augmented assignment.
# expect: ok
from typing import TypedDict

class Counts(TypedDict):
    value: int

class Counter:
    value: int

    def __init__(self) -> None:
        self.value = 1

counter = Counter()
counter.value += 2
items: list[int] = [1]
items[0] += 3
values: dict[str, int] = {"count": 1}
values["count"] += 4
counts: Counts = {"value": 1}
counts["value"] += 5
