# Feature: ClassVar requirement in a protocol (fail)
# A protocol field declared `ClassVar[str]` demands class-level state on the
# implementor too; a plain mutable instance field does not satisfy it
# (typing spec, "ClassVar"; upstream `classes_classvar.py`, ProtoA).
# expect: AP2010
from typing import ClassVar, Protocol


class ProtoA(Protocol):
    x: ClassVar[str]


class ImplBad:
    x: str


a: ProtoA = ImplBad()
