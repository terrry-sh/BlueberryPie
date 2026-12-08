def parse(text: str) -> str:
    return text

class Counter:
    value: int = 0

def pick(x: int) -> int | str:   # union returns need an explicit annotation
    if x > 0:
        return 1
    return "one"

def add_one(x: int):             # inferred as `int`
    return x + 1

count = 5               # inferred as `int` (specific, unambiguous)
result: int | None = None
