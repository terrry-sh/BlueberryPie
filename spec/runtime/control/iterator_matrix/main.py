total: int = 0
for value in (1, 2):
    total += value
for value in [3, 4]:
    total += value
for value in {5, 6}:
    total += value
for key in {'a': 7, 'b': 8}:
    total += 1
for character in 'xy':
    total += 1
print(total)
values: list[int] = [1]
for value in values:
    print('live', value)
    if value < 3:
        values.append(value + 1)
for left in [1, 2]:
    for right in [3, 4]:
        print(left + right)
