class Manager:
    def __enter__(self) -> int:
        print("enter")
        raise ValueError("entry failed")

    def __exit__(self, kind: object, error: object, trace: object) -> bool:
        print("wrong exit")
        return False

try:
    with Manager():
        print("wrong body")
except ValueError:
    print("caught")
