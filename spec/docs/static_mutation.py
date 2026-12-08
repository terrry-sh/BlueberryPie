class Counter:
    value: int

    def __init__(self, initial: int) -> None:
        self.value = initial

    def increment(self) -> int:
        self.value = self.value + 1
        return self.value
