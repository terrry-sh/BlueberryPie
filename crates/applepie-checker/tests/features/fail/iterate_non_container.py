# Feature: Iterating a non-container (rejected)
# `for x in it:` requires a list (elements) or dict (keys); iterating a
# scalar has no statically known element type.
# expect: AP2060
for c in 5:
    print(c)
