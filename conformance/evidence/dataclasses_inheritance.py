# upstream: dataclasses_inheritance.py
# expect: AP2102 AP2102
from dataclasses import dataclass
from typing import ClassVar


@dataclass
class Base:
    value: int
    label: str = "base"
    shared: ClassVar[int] = 1


@dataclass
class Child(Base):
    label: str = "child"
    active: bool = True


child: Child = Child(1)
value: int = child.value
label: str = child.label


@dataclass
class StorageBase:
    value: int
    shared: ClassVar[int] = 1


@dataclass
class Bad(StorageBase):
    value: ClassVar[int]
    shared: int
