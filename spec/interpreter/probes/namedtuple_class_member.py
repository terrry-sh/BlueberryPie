from typing import NamedTuple
class Pair(NamedTuple):
    value: int
    def double(self) -> int:
        return self.value * 2
