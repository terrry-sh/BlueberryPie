# Feature: Field initialization and mutation
# Fields are assigned on every path through __init__, read in methods, and may
# be reassigned (non-Final) in any method.
# expect: ok
class Counter:
    count: int
    label: str

    def __init__(self, start: int) -> None:
        self.count = start
        self.label = "counter"

    def increment(self) -> int:
        self.count = self.count + 1
        return self.count

    def name(self) -> str:
        return self.label