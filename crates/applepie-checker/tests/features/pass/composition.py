# Feature: Composition — protocols, narrowing, aliases, builtins (ok)
# The checked surfaces compose: an aliased typing import annotates a dict,
# `get` yields an Optional, `!= None` narrows it for member access, and a
# protocol-typed parameter accepts any conforming instance.
# expect: ok
from typing import Protocol
from typing import Dict as D

class Named(Protocol):
    name: str

    def describe(self) -> str:
        return ""

class City:
    name: str

    def __init__(self, name: str) -> None:
        self.name = name

    def describe(self) -> str:
        return "city:" + self.name

registry: D[str, City] = {"paris": City("paris")}
maybe: City | None = get(registry, "paris")

def show(item: Named) -> str:
    if item != None:
        return item.describe()
    return "unknown"

if maybe != None:
    print(show(maybe))
    print(len(registry))
