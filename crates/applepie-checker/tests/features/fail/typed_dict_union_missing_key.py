# expect: AP2060
from typing import TypedDict


class Left(TypedDict):
    shared: int
    only_left: str


class Right(TypedDict):
    shared: int


def bad(item: Left | Right) -> str:
    return item["only_left"]
