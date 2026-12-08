# Feature: Nested fixed-tuple unpacking preserves each position type.
# expect: ok
flag, (number, text) = (True, (2, "x"))
checked_flag: bool = flag
checked_number: int = number
checked_text: str = text
