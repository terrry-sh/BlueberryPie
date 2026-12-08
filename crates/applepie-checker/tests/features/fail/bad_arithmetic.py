# Feature: Arithmetic on incompatible types (rejected)
# Operators apply only to compatible operand types (int/float, str/str, ...).
# expect: AP2050
x: int = 1 + "a"
