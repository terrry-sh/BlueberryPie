# Feature: Field not initialized (rejected)
# Every annotated field must be assigned on every path through __init__.
# expect: AP2201
class C:
    value: int

    def __init__(self, v: int) -> None:
        x = 1