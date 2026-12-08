def mark(value: int) -> int:
    print("mark", value)
    return value

print(1 < mark(2) < 3)
print(3 < mark(2) < mark(4))
