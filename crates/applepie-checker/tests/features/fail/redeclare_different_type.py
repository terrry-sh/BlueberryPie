# Feature: Redeclaring a name with a different type (rejected)
# A second annotation for the same name in the same scope must match the
# first: otherwise every later read would silently change type. Same-type
# redeclarations and shadowing an enclosing scope's name stay allowed.
# expect: AP2011
x: int = 1
x: str = "s"
