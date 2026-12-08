# Feature: a later manager may fail before its tuple target is bound.
# expect: AP2002
class Manager:
    def __enter__(self) -> tuple[int, str]:
        return (1, "ok")
    def __exit__(self, kind: object, error: object, trace: object) -> bool:
        return True

with Manager() as (first_number, first_label), Manager() as (later_number, later_label):
    pass
first: int = first_number
second: str = first_label
third: str = later_label
