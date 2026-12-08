from typing import TypedDict, Unpack

class Payload(TypedDict):
    x: int
    y: int

def combine(*, x: int, y: int) -> int:
    return x * 10 + y

p: Payload = {"x": 2, "y": 3}
print(combine(**p))
print(Payload(x=4, y=5))

def forward(**kwargs: Unpack[Payload]) -> int:
    return combine(**kwargs)

print(forward(x=6, y=7))
