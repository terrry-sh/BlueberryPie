# Feature: Callable return-type mismatch (rejected)
# A lambda assigned to a Callable annotation must match its declared return
# type.
# expect: AP2010
from typing import Callable

fn: Callable[[int], str] = lambda: "s"
