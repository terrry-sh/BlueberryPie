empty = ()
single: tuple[int] = (3,)
nested: tuple[tuple[int], int] = (single, 4)
print(empty, single, nested, (1, 2) + (3,))
print(nested[0][0], nested[-1], single == (3,))
a, b = (5, 6)
print(a, b)
lookup: dict[tuple[int, int], str] = {(1, 2): 'ok'}
print(lookup[(1, 2)])
