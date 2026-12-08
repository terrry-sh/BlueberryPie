# Feature: Unknown typing name (rejected)
# `from typing import ...` accepts only the approved surface.
# expect: AP3003
from typing import NoSuch
