from typing import TypedDict
class Payload(TypedDict):
    x: int
    y: int
print('must not execute')
value: Payload = {'x': 1}
