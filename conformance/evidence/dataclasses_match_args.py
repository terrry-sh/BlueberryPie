# upstream: dataclasses_match_args.py
# expect: AP2040
from dataclasses import KW_ONLY, dataclass
from typing import ClassVar, Literal


@dataclass
class Matchable:
    key: int
    _: KW_ONLY
    label: str


args: tuple[Literal["key"]] = Matchable.__match_args__


@dataclass(match_args=False)
class Hidden:
    key: int


print(Hidden.__match_args__)


@dataclass(match_args=True)
class Explicit:
    __match_args__: ClassVar[tuple[Literal["alias"]]]
    alias: str


explicit: tuple[Literal["alias"]] = Explicit.__match_args__
