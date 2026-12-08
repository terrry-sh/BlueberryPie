empty: list[int] = []
for value in empty:
    print('wrong')
else:
    print('empty else')
for value in [1]:
    print('once', value)
else:
    print('once else')
for value in [1, 2, 3]:
    if value == 1:
        continue
    print('many', value)
    if value == 2:
        break
else:
    print('wrong else')
count: int = 0
while count < 2:
    count += 1
else:
    print('while else', count)

def find(items: list[int]) -> int:
    for item in items:
        if item > 2:
            return item
    return -1
print(find([1, 3]), find([]))
