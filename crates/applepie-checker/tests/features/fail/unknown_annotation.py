# Feature: Unknown annotation names (rejected)
# An annotation that resolves to nothing would bind an implicit-`Any` value;
# every spelling must name a checked primitive, typing surface, or class.
# expect: AP2001
x: Mystery = 1
print(x)
