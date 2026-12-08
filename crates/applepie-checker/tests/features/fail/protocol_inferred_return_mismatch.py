# Feature: Protocol conformance uses inferred returns (rejected)
# Conformance is checked against a method's real (body-inferred) return
# type, not a placeholder: an implementation returning str does not satisfy
# a protocol method declared `-> int`.
# expect: AP2102
from typing import Protocol

class P(Protocol):
    def get(self) -> int:
        return 0

class Impl(P):
    def get(self):
        return "s"
