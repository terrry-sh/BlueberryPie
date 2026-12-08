# Feature: Incompatible protocol field type (rejected)
# The implementor's field type must be acceptable where the protocol's type
# is expected.
# expect: AP2102
class P(Protocol):
    value: int

class C(P):
    value: str