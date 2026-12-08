# Feature: ClassVar type depending on the class's own parameters (fail)
# A class variable is shared across every instantiation, so its type may
# not mention the class's own type parameters, at any depth (typing spec,
# "ClassVar").
# expect: AP1011
from typing import ClassVar


class Box[T]:
    hits: ClassVar[T] = 0
