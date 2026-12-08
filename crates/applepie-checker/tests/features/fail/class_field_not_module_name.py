# Feature: Class fields are not module names (rejected)
# A field declaration lives on the class record only: reading the bare name
# at module scope is an unresolved name, not a lookup of the field.
# expect: AP2001
class C:
    value: int = 3

print(value)
