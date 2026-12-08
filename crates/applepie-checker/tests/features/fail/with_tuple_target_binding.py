# Feature: unpacked with targets obey existing binding types.
# expect: AP2011
class Manager:
    def __enter__(self) -> tuple[int, str]:
        return (1, "ok")
    def __exit__(self, kind: object, error: object, trace: object) -> bool:
        return False

label: int = 1
with Manager() as (number, label):
    pass
