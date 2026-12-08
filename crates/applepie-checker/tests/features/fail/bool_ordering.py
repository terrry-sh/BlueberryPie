# Feature: Ordering booleans (rejected)
# The runtime defines `<` only for numbers, strings, and lists; comparing
# bools with ordering operators raises TypeError, so `==`/`!=` must be used.
# expect: AP2050
first: bool = True < False
