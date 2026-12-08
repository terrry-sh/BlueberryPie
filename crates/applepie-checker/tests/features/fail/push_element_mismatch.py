# Feature: push with an element of the wrong type (rejected)
# `push(lst, v)` appends only values of the list's element type, keeping the
# list's declared element type trustworthy after mutation.
# expect: AP2031
xs: list[int] = [1]
push(xs, "one")
