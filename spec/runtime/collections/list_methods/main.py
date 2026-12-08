values: list[int] = []
alias = values
print(values.append(1), values.extend((2, 3)))
print(values, alias)
values.extend([])
values.append(4)
print(values[0], values[-1], len(values))
try:
    print(values[99])
except IndexError:
    print('index error')
