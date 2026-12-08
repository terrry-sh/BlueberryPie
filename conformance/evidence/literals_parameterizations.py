# upstream: literals_parameterizations.py
# adapted existing behavior only
# Feature: typing.Literal (pass)
# Constant types per the typing spec "special types" chapter: parameters and
# variables restricted to specific int/str/bool values. Multiple parameters
# form a union; `Literal[None]` is plain `None`.
# expect: ok
from typing import Literal


def set_mode(mode: Literal["fast", "slow"]) -> str:
    return mode


flag: Literal[True] = True
neg: Literal[-1] = -1
none_lit: Literal[None] = None

a: str = set_mode("fast")
b: str = set_mode("slow")
