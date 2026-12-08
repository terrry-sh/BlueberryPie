values: list[int] = [0, 1, 2, 3]

def receiver() -> list[int]:
    print('receiver')
    return values

def bound(value: int) -> int:
    print(value)
    return value

def replacement() -> list[int]:
    print('replacement')
    return [8, 9]

receiver().extend(replacement())
values[bound(1):bound(3):bound(1)] = replacement()
print(values)
print(values[99:], values[-99:2], values[3:0:-2])
values[4:2] = [7]
print(values)
values[::-1] = values
print(values)
