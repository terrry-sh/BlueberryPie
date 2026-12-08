# Feature: with tuple targets cannot bind the same name twice.
# expect: AP0001
class Manager:
    def __enter__(self) -> tuple[int, int]:
        return (1, 2)
    def __exit__(self, kind: object, error: object, trace: object) -> bool:
        return False

with Manager() as (number, number):
    pass
