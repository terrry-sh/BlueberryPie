values: dict[str, int] = {'a': 1, 'b': 2}
def change(key: str) -> str:
    values['c'] = 3
    print('visit', key)
    return key
try:
    selected: list[str] = [change(key) for key in values]
except RuntimeError:
    print('changed during traversal')
print(len(values))
