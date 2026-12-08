# Feature: Final field initialization (ok)
# A Final field is assigned exactly in __init__ and read anywhere.
# expect: ok
from typing import Final

class Config:
    port: Final[int]

    def __init__(self, port: int) -> None:
        self.port = port

    def get_port(self) -> int:
        return self.port