# Feature: Bare Final annotation (fail)
# `Final` without a parameter declares no type at all; the field would be
# permanently untyped.
# expect: AP1009
from typing import Final

x: Final = 5
