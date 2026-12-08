# Feature: Every chained target retains its own declared type.
# expect: AP2011
left: int = 1
right: str = "ready"
left = right = 2
