# Feature: Final instance field reassignment (rejected)
# A Final field may be assigned only in the class's own __init__.
# expect: AP2041
from typing import Final

class Config:
    port: Final[int]

    def __init__(self) -> None:
        self.port = 80

c = Config()
c.port = 443