# Feature: with targets reuse checked nested, list, and starred unpacking.
# expect: ok
class Manager:
    def __enter__(self) -> tuple[int, tuple[str, str, str]]:
        return (1, ("a", "b", "c"))
    def __exit__(self, kind: object, error: object, trace: object) -> bool:
        return False

with Manager() as [number, (first, *middle, last)]:
    n: int = number
    a: str = first
    rest: list[str] = middle
    z: str = last
