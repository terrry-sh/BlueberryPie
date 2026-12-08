# Feature: Typed variadic declarations
# expect: ok
def collect(head: int, *args: int, label: str = "x", **kwargs: str) -> int:
    values: tuple[int, ...] = args
    labels: dict[str, str] = kwargs
    return head

n: int = collect(1, 2, 3, label="ok", extra="value")
