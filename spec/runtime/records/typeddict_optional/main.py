from typing import NotRequired, TypedDict, Unpack

class Base(TypedDict):
    key: int

class Payload(Base):
    note: NotRequired[str]

def consume(**kwargs: Unpack[Payload]) -> None:
    print(kwargs)

first: Payload = {'key': 2}
second: Payload = {'key': 3, 'note': 'ok'}
print(first, second)
second['note'] = 'changed'
print(second['note'])
consume(**first)
consume(**second)
