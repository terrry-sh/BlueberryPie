# upstream: dataclasses_frozen.py
# expect: AP2041 AP2104 AP2104
from dataclasses import dataclass


@dataclass(frozen=True)
class FrozenBase:
    value: float


base: FrozenBase = FrozenBase(1)
base.value = 2


@dataclass
class MutableChild(FrozenBase):
    label: str = ""


@dataclass
class MutableBase:
    value: int


@dataclass(frozen=True)
class FrozenChild(MutableBase):
    label: str = ""


@dataclass(frozen=True)
class Narrowed(FrozenBase):
    value: int
