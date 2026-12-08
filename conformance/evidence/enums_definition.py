# upstream: enums_definition.py
# adapted existing behavior only
# Feature: Enum member singleton types and narrowing (pass)
# expect: ok

from enum import Enum
from typing import Literal


class Color(Enum):
    RED = 1
    CRIMSON = 1
    GREEN = 2
    BLUE = 3


type Primary = Literal[Color.RED]


def label(color: Literal[Color.RED, Color.GREEN, Color.BLUE]) -> str:
    if color == Color.CRIMSON:
        red: Primary = color
        return "red"
    if color in (Color.GREEN,):
        green: Literal[Color.GREEN] = color
        return "green"
    blue: Literal[Color.BLUE] = color
    return "blue"


colors: list[Color] = [Color.RED, Color.GREEN]
primary: Primary = Color.CRIMSON

