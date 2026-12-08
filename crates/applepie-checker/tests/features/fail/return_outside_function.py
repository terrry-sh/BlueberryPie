# Feature: return outside a function (rejected)
# A module-level `return` is not valid Python (CPython: SyntaxError), so it
# fails the subset parse instead of reaching type checking.
# expect: AP0001
x: int = 1
return 1
