# expect: AP2031
# M13: a pinned construction checks its arguments against the expected
# parameter types at the call site (`AP2031`), not as a downstream
# assignment mismatch.
class Box[T]:
    value: T

    def __init__(self, value: T) -> None:
        self.value = value

b: Box[int] = Box("x")
