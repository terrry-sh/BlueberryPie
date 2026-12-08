# Feature: Final field reassignment (rejected)
# A Final field may be assigned only in __init__; assigning it in any other
# method is a mutation-safety violation.
# expect: AP2041
from typing import Final

class C:
    value: Final[int]

    def __init__(self, v: int) -> None:
        self.value = v

    def set(self, v: int) -> None:
        self.value = v