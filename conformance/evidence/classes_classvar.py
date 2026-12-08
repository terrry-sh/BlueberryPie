# upstream: classes_classvar.py
# adapted existing behavior only
# Feature: typing.ClassVar (pass)
# `ClassVar[T]` marks class-level state (typing spec "qualifiers"): declared
# with a default in the class body, readable through instances and the class
# object, and never assignable through an instance.
# expect: ok
from typing import ClassVar


class Registry:
    count: ClassVar[int] = 0
    label: str

    def __init__(self, label: str) -> None:
        self.label = label


r: Registry = Registry("a")
n: int = r.count
m: int = Registry.count
