# Feature: Bare Callable annotation (fail)
# A `Callable` without a full `[params], return` instantiation cannot be
# called statically.
# expect: AP1009
from typing import Callable

handler: Callable
