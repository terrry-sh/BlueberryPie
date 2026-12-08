# Feature: ClassVar outside a class body (fail)
# `ClassVar` marks class-level state (typing spec "qualifiers"); on a module
# or local variable it is a misapplication the subset rejects.
# expect: AP1011
from typing import ClassVar

count: ClassVar[int] = 0
