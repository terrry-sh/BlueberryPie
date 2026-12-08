# Feature: Self outside a class (fail)
# `Self` is only meaningful inside a class body; at module level it resolves
# to nothing, which is an unresolved-name error — never an implicit `Any`.
# expect: AP2001
from typing import Self

x: Self = 1
