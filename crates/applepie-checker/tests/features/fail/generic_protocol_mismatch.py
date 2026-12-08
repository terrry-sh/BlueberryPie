# expect: AP2101 AP2102
# M14: declaration-time conformance checks against the substituted members —
# a missing member reports against `Container[int]`, and an incompatible
# member type shows what the instantiated protocol requires.
class Container[T](Protocol):
    item: T

    def get(self) -> T:
        return self.item

class Missing(Container[int]):
    def get(self) -> int:
        return 0

class Wrong(Container[int]):
    item: str

    def get(self) -> int:
        return 0
