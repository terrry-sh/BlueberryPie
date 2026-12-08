values: list[int] = [0, 1, 2, 3]
alias: list[int] = values
values.append(4)
values.extend((5, 6))
values += (7, 8)
print(alias)
print(values[1:-1:2], values[::-1])
values[1:3] = [10, 11, 12]
values[::2] = [20, 21, 22, 23, 24]
print(alias)
values[:] = values
values.extend(values)
print(len(alias), alias[-1])
print('aé🦊z'[::-1], 'aé🦊z'[1:3])
pair: tuple[int, str, int] = (1, 'two', 3)
print(pair[::-1])
