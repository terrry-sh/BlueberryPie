print("values")
current: int = 41


def answer() -> int:
    global current
    current += 1
    return current
