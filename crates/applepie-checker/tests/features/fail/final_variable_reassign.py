# Feature: Final variables (rejected reassignment)
# `Final[T]` is single-assignment wherever it applies: a variable declared
# Final cannot be reassigned, mirroring the field rule.
# expect: AP2041
from typing import Final

limit: Final[int] = 10
limit = 20
