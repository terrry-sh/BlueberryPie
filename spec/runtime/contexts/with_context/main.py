class Manager:
    value: int

    def __init__(self, value: int) -> None:
        self.value = value

    def __enter__(self) -> int:
        print("enter", self.value)
        if self.value == 3:
            raise ValueError("entry failed")
        return self.value

    def __exit__(self, kind: object, error: object, trace: object) -> bool:
        print("exit", self.value, kind is None, error is None)
        return self.value == 2

with Manager(1) as first, Manager(2) as second:
    print("body", first, second)
    raise ValueError("suppressed")
print("after")

try:
    with Manager(1), Manager(3):
        print("never")
except ValueError:
    print("caught entry")
