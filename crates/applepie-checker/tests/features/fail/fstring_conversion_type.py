# Feature: conversions do not bypass the checked string-field type.
# expect: AP2050
number: int = 3
message: str = f"{number!r}"
