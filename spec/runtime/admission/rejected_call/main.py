print('must not run')

def required(value: int, /) -> int:
    return value

print(required(value=1))
