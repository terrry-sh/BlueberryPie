from typing import TypeIs


def is_int(value: int | str) -> TypeIs[int]:
    return isinstance(value, int)


value: int | str = 41
if is_int(value):
    print(value + 1)
