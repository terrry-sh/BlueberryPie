from transforms import map_values


def size(value: str) -> int:
    return len(value)


def lengths(values: list[str]) -> list[int]:
    return map_values(values, size)


sample: list[int] = lengths(["a", "bbb"])
