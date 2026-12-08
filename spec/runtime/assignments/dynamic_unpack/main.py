def pair(values: list[int]) -> None:
    first, second = values
    print("pair", first, second)

def starred(values: list[int]) -> None:
    first, *middle, last = values
    print("star", first, middle, last)

pair([1, 2])
for values in [[1], [1, 2, 3]]:
    try:
        pair(values)
    except ValueError:
        print("bad pair", len(values))

starred([1, 2, 3, 4])
try:
    starred([])
except ValueError:
    print("bad star 0")
try:
    starred([1])
except ValueError:
    print("bad star 1")
