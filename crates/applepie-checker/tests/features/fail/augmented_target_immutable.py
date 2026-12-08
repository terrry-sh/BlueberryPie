# Feature: augmented assignment cannot update immutable record fields.
# expect: AP2041
from typing import NamedTuple

class Pair(NamedTuple):
    value: int

pair = Pair(1)
pair.value += 1
