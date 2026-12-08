values: set[int] = {1, 2}
try:
    for item in values:
        values.add(3)
except RuntimeError:
    print('set changed')
print(len(values))
