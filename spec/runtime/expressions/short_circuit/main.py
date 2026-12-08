def left() -> int:
    print('left')
    return 0

def right() -> int:
    print('right')
    return 2

x: int = left() and right()
y: int = left() or right()
print(x, y)
