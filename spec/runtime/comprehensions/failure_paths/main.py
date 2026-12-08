state: list[int] = []
def item(value: int) -> int:
    state.append(value)
    if value == 3:
        raise ValueError('late')
    return value
try:
    result: list[int] = [item(value) for value in [1, 2, 3]]
except ValueError:
    print('result failure', state)
print('after', state)
