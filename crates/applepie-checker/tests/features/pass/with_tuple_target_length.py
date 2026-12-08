# Feature: Checked unpacking leaves arity errors to runtime ValueError handling.
# expect: ok
class Manager:
    def __enter__(self) -> tuple[int, str]:
        return (1, "ok")
    def __exit__(self, kind: object, error: object, trace: object) -> bool:
        return False

with Manager() as (only,):
    pass
