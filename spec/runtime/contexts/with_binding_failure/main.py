class Manager:
    def __enter__(self) -> list[int]:
        print("enter")
        return [1, 2]

    def __exit__(self, kind: object, error: object, trace: object) -> bool:
        print("exit", kind is None)
        return False

try:
    with Manager() as (first, second, third):
        print("never")
except ValueError:
    print("caught")
