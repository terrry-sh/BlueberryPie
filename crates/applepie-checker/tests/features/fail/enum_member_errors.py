# Feature: Enum members remain nominal and immutable (fail)
# expect: AP2010 AP2010 AP2010 AP2040 AP2041 AP2001

from enum import Enum


class Color(Enum):
    RED = 1


class Status(Enum):
    RED = 1


raw: Color = 1
underlying: int = Color.RED
other: Color = Status.RED
missing: Color = Color.MISSING
Color.RED = 2
lookup: Color = Color(1)

