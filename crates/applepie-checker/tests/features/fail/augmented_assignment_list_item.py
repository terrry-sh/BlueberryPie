# Feature: In-place list extension checks every inserted item type.
# expect: AP2011
items: list[int] = [1]
items += ["bad"]
