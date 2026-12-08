# Feature: Dictionary comprehension keys must have a checked hashable scalar type.
# expect: AP2060
xs: list[int] = [1, 2]
bad = {[item]: item for item in xs}
