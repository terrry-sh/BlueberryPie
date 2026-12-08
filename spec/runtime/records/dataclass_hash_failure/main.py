from dataclasses import dataclass

@dataclass(unsafe_hash=True)
class Mutable:
    values: list[int]

try:
    Mutable([1]).__hash__()
except TypeError:
    print('unhashable field')

@dataclass(frozen=True)
class Number:
    value: float

print(Number(1.5).__hash__(), Number(-1.0).__hash__(), Number(0.0).__hash__())

@dataclass(frozen=True)
class Nested:
    number: Number
    pair: tuple[int, int]

print(Nested(Number(1.5), (2, 3)).__hash__())
