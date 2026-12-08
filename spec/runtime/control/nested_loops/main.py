for outer in [1, 2]:
    for inner in [1, 2, 3]:
        if inner == 1:
            continue
        print(outer, inner)
        break
    else:
        print('wrong')
else:
    print('outer done')

counter: int = 0
while counter < 2:
    counter += 1
else:
    print(counter)
while True:
    break
else:
    print('wrong')

rows: list[tuple[int, int, int]] = [(1, 2, 3)]
for first, *rest in rows:
    print(first, rest)
for single, *empty in [(4,)]:
    print(single, empty)

values: list[int] = [1]
for value in values:
    print(value)
    if value < 3:
        values.append(value + 1)
