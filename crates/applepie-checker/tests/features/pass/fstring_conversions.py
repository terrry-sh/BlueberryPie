# Feature: checked string fields admit Python's three conversions.
# expect: ok
name: str = "Ada"
message: str = f"{name!s} {name!r} {name!a}"
