# Feature: Self-returning methods in protocols (pass)
# A protocol method declaring `-> Self` is satisfied by an implementor
# returning its own type or its own `Self` — the protocol's view of `Self`
# is the protocol itself, the implementor's is the implementor (typing
# spec, "Self" / "Protocols").
# expect: ok
from typing import Protocol, Self


class HasParent(Protocol):
    def get_parent(self) -> Self:
        return self


class Node:
    def get_parent(self) -> Self:
        return self


p: HasParent = Node()
again: HasParent = p.get_parent()
