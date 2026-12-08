# Feature: isinstance, TypeIs, and TypeGuard narrowing
# expect: ok
from typing import TypeGuard, TypeIs

def is_text(value: int | str) -> TypeIs[str]:
    return isinstance(value, str)

def is_number(value: int | str) -> TypeGuard[int]:
    return isinstance(value, int)

def consume(value: int | str) -> int:
    if is_text(value):
        text: str = value
        return len(text)
    number: int = value
    return number

def positive(value: int | str) -> int:
    if is_number(value):
        number: int = value
        return number
    return 0
