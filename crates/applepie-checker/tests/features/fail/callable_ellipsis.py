# Feature: Callable with `...` parameters (fail)
# `Callable[..., R]` leaves the signature partially unchecked, so every
# Callable parameter must be declared explicitly.
# expect: AP1009
from typing import Callable

handler: Callable[..., int]
