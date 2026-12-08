values: list[int] = [0]

def value() -> int:
    print('value')
    return 7

def index() -> int:
    print('index')
    return 0

def assign() -> None:
    values[index()] = value()

assign()
print(values[0])
