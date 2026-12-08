# Feature: Callable assignment mismatch (rejected)
# A function or lambda assigned to a Callable annotation must match its
# parameter list and return type.
# expect: AP2010
from typing import Callable

def twice(x: int) -> int:
    return x * 2

bad: Callable[[str], int] = twice