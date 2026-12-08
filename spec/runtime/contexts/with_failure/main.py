class Manager:
    value: int

    def __init__(self, value: int) -> None:
        self.value = value

    def __enter__(self) -> int:
        print("enter", self.value)
        return self.value

    def __exit__(self, kind: object, error: object, trace: object) -> bool:
        print("exit", self.value, kind is None)
        if self.value == 2:
            raise TypeError("exit failed")
        return False

try:
    with Manager(1), Manager(2):
        print("body")
        raise ValueError("body failed")
except TypeError as error:
    print("caught", error)
print("done")
