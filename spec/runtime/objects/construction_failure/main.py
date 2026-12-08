class Record:
    value: int
    def __init__(self, value: int) -> None:
        print('init', value)
        if value < 0:
            raise ValueError('bad value')
        self.value = value

try:
    broken = Record(-1)
except ValueError:
    print('caught')
valid = Record(4)
print(valid.value)
