# Feature: Unary negation on a non-number (rejected)
# `-x` requires a numeric operand.
# expect: AP2050
x: int = -True
