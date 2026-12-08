# Feature: List element-type mismatch (rejected)
# A list literal assigned to list[T] must have all elements of type T.
# expect: AP2010
xs: list[int] = [1, "a"]
