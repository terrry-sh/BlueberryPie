values: list[int] = [1, 2, 3]
for value in values:
    if value == 1:
        continue
    print(value)
else:
    print('exhausted')

for value in values:
    if value == 2:
        break
else:
    print('wrong')

for char in 'é🦊':
    print(char)

def first(items: list[int]) -> int:
    for item in items:
        return item
    return -1

print(first(values), first([9]))
