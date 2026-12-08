# Feature: Literal rejects floating-point members (fail)
# The typing spec forbids float values as `Literal` parameters (int, str,
# bytes, bool, enum members, and None only; bytes/enum have no checked
# surface in the subset).
# expect: AP1009
from typing import Literal

ratio: Literal[0.5] = 0.5
