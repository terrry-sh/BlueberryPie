def key(value: int) -> int:
    print('key', value)
    return value

def result(value: int) -> int:
    print('value', value)
    return value * 2

mapping: dict[int, int] = {key(value): result(value) for value in [2, 1, 2]}
print(mapping)
