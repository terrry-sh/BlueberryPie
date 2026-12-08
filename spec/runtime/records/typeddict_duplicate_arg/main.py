from typing import TypedDict
class Payload(TypedDict):
    x: int

def consume(*, x: int) -> None:
    print(x)
value: Payload = {'x': 1}
print('must not execute')
consume(x=2, **value)
