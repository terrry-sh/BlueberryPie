# Feature: Boolean arithmetic (rejected)
# Bools are not numbers in the checked subset: `True + True` raises
# TypeError at runtime on every execution, so it is rejected statically.
# expect: AP2050
total: int = True + True
