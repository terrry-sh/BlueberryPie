# Feature: Protocol body restriction (rejected)
# A protocol class may contain only annotated field declarations and method
# definitions.
# expect: AP2103
class P(Protocol):
    value: int
    print(1)