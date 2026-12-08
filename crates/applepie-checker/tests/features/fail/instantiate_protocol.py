# Feature: Instantiating a protocol (rejected)
# Protocols are structural contracts; they cannot be constructed.
# expect: AP2001
class P(Protocol):
    value: int

p = P()