count: int = 1
def bump() -> int:
    global count
    count += 1
    return count
print(bump(), bump(), count)
