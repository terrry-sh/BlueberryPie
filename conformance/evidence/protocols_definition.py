# upstream: protocols_definition.py
# adapted existing behavior only
# Feature: Protocol conformance (ok)
# A concrete class deriving from a protocol implements every declared field
# and method with compatible types. Only classes deriving directly from
# Protocol are protocols; their subclasses are concrete implementations.
# expect: ok
class Shape(Protocol):
    area: int

    def scale(self, factor: int) -> int:
        return 0

class Square(Shape):
    area: int

    def scale(self, factor: int) -> int:
        return factor * factor