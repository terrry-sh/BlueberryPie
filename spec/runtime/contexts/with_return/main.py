class Manager:
    def __enter__(self) -> tuple[int, int]:
        print("enter")
        return (2, 3)

    def __exit__(self, kind: object, error: object, trace: object) -> bool:
        print("exit")
        return False

def run() -> int:
    with Manager() as (left, right):
        print(left, right)
        return left + right
    return 0

print(run())
