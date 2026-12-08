print('must not run')

class Counter:
    value: int

    def __init__(self) -> None:
        self.value = 0

    def bump(self) -> None:
        self.value += 1
