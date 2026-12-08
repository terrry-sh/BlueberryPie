# Feature: ClassVar protocol requirement satisfied (pass)
# An implementor whose matching field is itself `ClassVar` satisfies a
# protocol's `ClassVar` requirement; plain fields still satisfy plain
# protocol fields.
# expect: ok
from typing import ClassVar, Protocol


class ProtoA(Protocol):
    x: ClassVar[str]


class ImplGood:
    x: ClassVar[str]


class PlainProto(Protocol):
    y: int


class PlainImpl:
    y: int


a: ProtoA = ImplGood()
b: PlainProto = PlainImpl()
