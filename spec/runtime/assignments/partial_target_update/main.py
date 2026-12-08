first: int = 0
second: int = 0
try:
    first, (second, third) = (1, (2,))
except ValueError:
    print(first, second)
