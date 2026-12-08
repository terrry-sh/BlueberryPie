# Feature: Literal value mismatch (fail)
# A call argument must be one of the exact constants the `Literal` admits;
# any other value of the same base type is a type error.
# expect: AP2031
from typing import Literal


def set_mode(mode: Literal["fast", "slow"]) -> None:
    return None


set_mode("fast")
set_mode("medium")
