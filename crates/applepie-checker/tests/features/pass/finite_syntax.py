# Feature: Pass, exact tuple unpacking, dictionary comprehensions, and tuple slices.
# expect: ok
class Marker:
    pass

def build(xs: list[int]) -> dict[int, str]:
    pass
    number, label = (1, "one")
    reversed_pair: tuple[str, int] = (number, label)[::-1]
    return {item: reversed_pair[0] for item in xs if item > 0}

result: dict[int, str] = build([1, 2])
