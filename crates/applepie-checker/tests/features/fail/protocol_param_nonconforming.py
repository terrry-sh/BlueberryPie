# Feature: Non-conforming instance where a protocol is expected (rejected)
# Substitutability checks the full member set: a class missing a required
# method (or with incompatible signatures) cannot flow into a protocol-typed
# slot.
# expect: AP2031
from typing import Protocol

class Named(Protocol):
    name: str

    def describe(self) -> str:
        return ""

class Anonymous:
    name: str

    def __init__(self) -> None:
        self.name = "nobody"

def show(item: Named) -> str:
    return item.describe()

print(show(Anonymous()))
