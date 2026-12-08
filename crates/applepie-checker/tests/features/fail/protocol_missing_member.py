# Feature: Missing protocol member (rejected)
# A concrete class deriving from a protocol must implement every declared
# field and method.
# expect: AP2101
class P(Protocol):
    value: int

    def scale(self, f: int) -> int:
        return 0

class C(P):
    def scale(self, f: int) -> int:
        return f