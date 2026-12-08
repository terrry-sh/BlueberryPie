from typing import NotRequired, TypedDict
class Payload(TypedDict):
    key: int
    note: NotRequired[str]
value: Payload = {'key': 3, 'note': 'ok'}
print(value.get('note'), value.pop('note'))
print(value)
