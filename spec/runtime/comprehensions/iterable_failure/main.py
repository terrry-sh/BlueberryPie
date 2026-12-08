def later(value: int) -> list[int]:
    print('iterable', value)
    if value == 2:
        raise ValueError('iterable failure')
    return [value]
try:
    values: list[int] = [inner for outer in [1, 2] for inner in later(outer)]
except ValueError:
    print('caught iterable')
print('outside')
