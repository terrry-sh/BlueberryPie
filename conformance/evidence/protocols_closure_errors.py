# upstream: protocols_* family
# expect: AP2010 AP2010 AP2001 AP2031 AP2101
from typing import Protocol


class Named(Protocol):
    name: str


class Empty:
    other: int


missing: Named = Empty()


class Reader(Protocol):
    def read(self, size: int) -> str:
        return ""


class BadReader:
    def read(self, size: str) -> str:
        return size


mismatch: Reader = BadReader()
invalid = Named()


class Unmarked(Protocol):
    value: int


candidate: Empty | int = Empty()
if isinstance(candidate, Unmarked):
    print(candidate)


class Broken(Named):
    other: int
