class Counter:
    value: int

    def __init__(self, start: int) -> None:
        self.value = start

    def add(self, amount: int) -> int:
        self.value = self.value + amount
        return self.value

c = Counter(3)
method = c.add
print(c.value)
print(method(4))
print(c.value)

class StepCounter:
    step: int = 2

    def __init__(self, value: int) -> None:
        self.value = value

    value: int

    def tick(self) -> int:
        self.value = self.value + self.step
        return self.value

s = StepCounter(5)
print(s.tick())
print(s.value)
