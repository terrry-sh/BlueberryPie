# Feature: Literal parameter must be a constant (fail)
# Only int/str/bool/None constants may appear inside `Literal[...]`; a name
# is not a constant the checker can pin (typing spec "special types").
# expect: AP1009
from typing import Literal

fast = "fast"

mode: Literal[fast] = "fast"
