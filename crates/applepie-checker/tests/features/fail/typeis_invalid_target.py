# Feature: TypeIs target must be compatible with the input
# expect: AP2032
from typing import TypeIs

def impossible(value: int) -> TypeIs[str]:
    return isinstance(value, str)
