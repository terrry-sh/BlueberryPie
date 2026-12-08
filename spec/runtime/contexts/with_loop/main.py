class Manager:
    value: int

    def __init__(self, value: int) -> None:
        self.value = value

    def __enter__(self) -> int:
        print("enter", self.value)
        return self.value

    def __exit__(self, kind: object, error: object, trace: object) -> bool:
        print("exit", self.value)
        return False

for value in [1, 2, 3]:
    with Manager(value) as item:
        if item == 2:
            continue
        if item == 3:
            break
        print("body", item)
print("done")
