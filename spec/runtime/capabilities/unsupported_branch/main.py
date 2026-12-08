print("must not run")

class Counter:
    value: int
    def __init__(self) -> None:
        self.value = 0

if False:
    counter = Counter()
    counter.value += 1
