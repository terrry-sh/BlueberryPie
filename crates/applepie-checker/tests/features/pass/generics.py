# Feature: Generic container and callable types
# list[T], dict[K, V], Callable[..., R], and Final[T] are first-class type
# expressions; values assigned to them must match.
# expect: ok
xs: list[int] = [1, 2, 3]
lookup: dict[str, int] = {"alice": 1}

def twice(x: int) -> int:
    return x * 2

fn: Callable[[int], int] = twice
