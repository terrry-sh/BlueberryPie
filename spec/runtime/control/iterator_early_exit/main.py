values: list[int] = [1, 2, 3]
for value in values:
    print('first', value)
    break
for value in values:
    print('again', value)

def first(items: list[int]) -> int:
    for item in items:
        return item
    return -1
print(first(values), first([]))
