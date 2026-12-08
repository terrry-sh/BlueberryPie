class Counter:
    value: int

    def __init__(self) -> None:
        self.value = 0

    def bump(self) -> int:
        self.value += 1
        return self.value

counter = Counter()
def choose(value: int = counter.bump()) -> int:
    return value
print("must not run")
