# Feature: Importing `Any` (rejected)
# `Any` is deliberately excluded from the approved typing surface; importing
# it is an import-boundary violation (writing it is AP1006; see
# fail/any_use.py).
# expect: AP3003
from typing import Any
