# Feature: Fixed-shape loop and comprehension targets.
# expect: ok
from typing import NamedTuple


class Pair(NamedTuple):
    number: int
    text: str


pairs: list[tuple[int, str]] = [(1, "a"), (2, "b")]
records: list[Pair] = [Pair(1, "a")]
for number, text in pairs:
    checked_number: int = number
    checked_text: str = text
for [number, text] in records:
    checked_number = number
    checked_text = text

texts: list[str] = [text for number, text in pairs if number > 0]
numbers: set[int] = {number for (number, text) in pairs}
lookup: dict[int, str] = {number: text for [number, text] in records}
