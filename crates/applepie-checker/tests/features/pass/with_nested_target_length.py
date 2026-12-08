# Feature: Checked unpacking leaves arity errors to runtime ValueError handling.
# expect: ok
class Manager:
    def __enter__(self) -> tuple[int, tuple[str]]:
        return (1, ("a",))
    def __exit__(self, kind: object, error: object, trace: object) -> bool:
        return False

with Manager() as [number, (first, second)]:
    pass
