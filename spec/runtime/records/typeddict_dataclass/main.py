from dataclasses import dataclass
from typing import TypedDict
print('before')
@dataclass
class Data(TypedDict):
    value: int
print(Data(value=3))
