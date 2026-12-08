empty: list[int] = []
for item in empty:
    print('wrong')
else:
    print('empty')

entries: dict[str, int] = {'b': 1, 'a': 2}
for key in entries:
    entries[key] = 7
    print(key, entries[key])

def once() -> tuple[int, int]:
    print('iterable')
    return (4, 5)

len: int = 10
keys: int = 20
for value in once():
    print(value)
print(len, keys)
