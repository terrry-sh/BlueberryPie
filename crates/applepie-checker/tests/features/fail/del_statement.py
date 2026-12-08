# Feature: `del` statement (fail)
# Deleting a binding invalidates definite-assignment facts arbitrarily.
# expect: AP0001
x = 1
del x
