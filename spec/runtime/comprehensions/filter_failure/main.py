def accept(value: int) -> bool:
    print('filter', value)
    if value == 2:
        raise ValueError('filter failure')
    return True
try:
    values: list[int] = [value for value in [1, 2, 3] if accept(value)]
except ValueError:
    print('caught filter')
print('outside')
