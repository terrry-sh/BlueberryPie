# upstream: dataclasses_hash.py
# expect: AP2040
from dataclasses import dataclass
from typing import Callable


@dataclass
class Mutable:
    value: int


print(Mutable.__hash__)


@dataclass(frozen=True)
class Frozen:
    value: int


frozen_hash: Callable[[Frozen], int] = Frozen.__hash__


@dataclass(unsafe_hash=True)
class Forced:
    value: int


forced_hash: Callable[[Forced], int] = Forced.__hash__


@dataclass
class Explicit:
    value: int

    def __hash__(self) -> int:
        return self.value


explicit_hash: Callable[[Explicit], int] = Explicit.__hash__
