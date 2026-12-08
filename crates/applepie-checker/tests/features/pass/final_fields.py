# Feature: Final fields
# typing.Final marks a field that may not be reassigned after initialization
# (reassignment is AP2041; see fail/final_reassign.py).
# expect: ok
from typing import Final

class Configuration:
    port: Final[int]

    def get_port(self) -> int:
        return self.port
