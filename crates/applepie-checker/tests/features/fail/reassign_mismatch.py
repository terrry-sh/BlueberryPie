# Feature: Reassignment type mismatch (rejected)
# A plain assignment to an already-typed name must keep its declared type.
# expect: AP2011
x: int = 1
x = "s"
