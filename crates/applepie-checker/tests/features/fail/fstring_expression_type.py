# Feature: interpolation expressions must be str.
# expect: AP2050
number: int = 2
message: str = f"number={number + 1}"
