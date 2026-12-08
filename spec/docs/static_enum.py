from enum import Enum
from typing import Literal

class Color(Enum):
    RED = 1
    CRIMSON = 1
    GREEN = 2

red: Color = Color.RED
alias: Literal[Color.RED] = Color.CRIMSON
