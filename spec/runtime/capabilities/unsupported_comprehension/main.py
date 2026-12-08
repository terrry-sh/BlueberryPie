class Counter:
    value: int

    def __init__(self) -> None:
        self.value = 0

    def bump(self) -> int:
        self.value += 1
        return self.value

counter = Counter()
print("must not run")
values: list[int] = [counter.bump() for ignored in [1, 2]]
