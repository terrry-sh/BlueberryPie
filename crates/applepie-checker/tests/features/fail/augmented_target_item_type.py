# Feature: augmented item results must fit the declared element type.
# expect: AP2050
items: list[int] = [1]
items[0] += "bad"
