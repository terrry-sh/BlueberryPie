def item(value: int) -> int:
    print('arg', value)
    return value

def combine(a: int, b: int, *rest: int, flag: int = 0, **named: int) -> int:
    print(a, b, rest, flag, named)
    return a + b + flag

pair: tuple[int, int] = (item(1), item(2))
print(combine(*pair, flag=item(3), extra=item(4)))
print(combine(5, 6))
