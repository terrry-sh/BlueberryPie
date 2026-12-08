def combine(a: int, b: int) -> int:
    return a + b
args: tuple[int, ...] = (1,)
print('before')
combine(*args)
