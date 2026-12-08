# upstream: protocols_runtime_checkable.py
# expect: AP0001
from typing import runtime_checkable


@runtime_checkable
class Concrete:
    value: int
