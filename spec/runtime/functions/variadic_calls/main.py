def collect(head: int, *args: int, label: str = "x", **kwargs: int) -> int:
    print(head, args, label, kwargs)
    return head

pair: tuple[int, int] = (2, 3)
print(collect(1, *pair, label="ok", extra=5))
print(collect(7))

def two(a: int, b: int) -> None:
    print(a, b)

two(*pair)
