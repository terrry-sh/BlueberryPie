def fail(kind: int) -> None:
    if kind == 1:
        raise TypeError("type")
    raise ValueError("value")

for kind in [1, 2]:
    try:
        fail(kind)
    except (ValueError, TypeError) as error:
        print("caught", error)
