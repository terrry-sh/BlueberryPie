# Feature: Membership tests
# `in`/`not in` are checked like `has`: list membership requires the element
# type, dict membership requires the key type, str accepts substrings.
# expect: ok
xs: list[int] = [1, 2, 3]
found: bool = 2 in xs
missing: bool = 9 not in xs

d: dict[str, int] = {"a": 1}
key_present: bool = "a" in d
key_absent: bool = "b" not in d

haystack: str = "apple pie"
sub: bool = "pie" in haystack
