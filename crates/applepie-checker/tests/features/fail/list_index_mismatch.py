# Feature: List subscript with a non-int index (rejected)
# List element access requires an `int` position; a string or bool index has
# no statically valid meaning.
# expect: AP2060
xs: list[int] = [1, 2, 3]
value: int = xs["first"]
