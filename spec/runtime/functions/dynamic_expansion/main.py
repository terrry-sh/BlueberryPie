def combine(a: int, b: int, *, extra: int = 0) -> int:
    return a + b + extra

def invoke(parts: tuple[int, ...]) -> int:
    return combine(*parts, extra=3)
print(invoke((1, 2)))
for parts in [(1,), (1, 2, 3)]:
    try:
        print(invoke(parts))
    except TypeError:
        print('binding error')

def same[T](left: T, right: T) -> T:
    return right
pair: tuple[int, ...] = (4, 5)
print(same(*pair))
items: list[int] = [6, 7]
print(combine(*items))
try:
    combine(*pair, a=9)
except TypeError:
    print('duplicate')
