# Feature: bool singletons admit identity tests and literal flow.
# expect: ok
from typing import Literal

flag: bool = True
result: bool = flag is True
other: bool = flag is not False
if flag is True:
    narrowed: Literal[True] = flag
if flag is False:
    opposite: Literal[False] = flag
