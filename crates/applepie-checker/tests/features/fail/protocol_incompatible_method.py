# Feature: Incompatible protocol method (rejected)
# The implementor's method must have the same arity, identical parameter
# types, and a compatible return type.
# expect: AP2102
class P(Protocol):
    def scale(self, f: int) -> int:
        return 0

class C(P):
    def scale(self, f: str) -> int:
        return 0