# Feature: Star imports (rejected)
# `from m import *` brings in unchecked names; it is prohibited.
# expect: AP1008
from typing import *
