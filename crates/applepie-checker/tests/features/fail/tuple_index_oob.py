# Feature: Tuple index out of range (fail)
# A product's length is part of its type: a constant index outside
# `0..len` has no statically valid element.
# expect: AP2060
pair: tuple[int, str] = (1, "s")
n: int = pair[2]
