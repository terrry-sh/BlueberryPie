numbers: dict[float, str] = {1: 'integer', 1.0: 'float'}
print(numbers, len(numbers), numbers[1.0])
zeros: dict[float, str] = {-0.0: 'negative', 0: 'integer'}
print(zeros, len(zeros))
big: int = 9223372036854775807 + 1
large: dict[float, str] = {big: 'integer', 9223372036854775808.0: 'float'}
print(large, len(large))
for key in numbers:
    numbers[1.0] = 'updated'
    print(key, numbers[key])
