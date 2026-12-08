# Feature: An augmented assignment writes to a Final binding.
# expect: AP2041
from typing import Final
x: Final[int] = 1
x += 1
