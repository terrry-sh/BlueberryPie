def seed() -> int:
    print('seed')
    return 4

def total(a: int, /, b: int = seed(), *, c: int = 2) -> int:
    return a + b + c

print(total(1), total(1, c=3, b=5))

def remember(value: int, seen: list[int] = []) -> list[int]:
    seen.append(value)
    return seen
print(remember(2), remember(3))
