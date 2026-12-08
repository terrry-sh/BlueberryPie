# Feature: with tuple targets require a statically fixed __enter__ result.
# expect: AP2060
class Manager:
    def __enter__(self) -> int:
        return 1
    def __exit__(self, kind: object, error: object, trace: object) -> bool:
        return False

with Manager() as (first, second):
    pass
