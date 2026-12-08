# Feature: Bare typing generics (fail)
# The capitalized `typing` spellings obey the same rule as their lowercase
# builtins: `List` without `[T]` is rejected.
# expect: AP1009
from typing import List

xs: List = []
