# Feature: a checked context manager may unpack a fixed __enter__ result.
# expect: ok
from typing import NamedTuple

class Pair(NamedTuple):
    number: int
    label: str

class Manager:
    def __enter__(self) -> tuple[int, str]:
        return (1, "ok")
    def __exit__(self, kind: object, error: object, trace: object) -> bool:
        return False

class NamedManager:
    def __enter__(self) -> Pair:
        return Pair(2, "named")
    def __exit__(self, kind: object, error: object, trace: object) -> bool:
        return False

with Manager() as (number, label):
    first: int = number
    second: str = label

with NamedManager() as (named_number, named_label):
    third: int = named_number
    fourth: str = named_label
