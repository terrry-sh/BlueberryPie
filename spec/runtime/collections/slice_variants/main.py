values: list[int] = [0, 1, 2, 3, 4, 5]
print(values[:], values[4:1:-2], values[::2], values[::-1])
values[1:4] = values[2:5]
print(values)
values[::-1] = values
print(values)
before = values[:]
try:
    values[::2] = [9]
except ValueError:
    print('length error', values == before)
step: int = 0
try:
    print(values[::step])
except ValueError:
    print('zero step')
