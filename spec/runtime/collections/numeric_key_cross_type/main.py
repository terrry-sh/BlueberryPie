values: dict[int | float | bool, str] = {True: 'bool'}
values[1] = 'int'
values[1.0] = 'float'
print(values, len(values), values[True])
items: set[int | float | bool] = {True, 1, 1.0, 2}
print(len(items), True in items, 1.0 in items)
