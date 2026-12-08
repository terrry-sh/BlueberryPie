# Feature: Ambiguous inference (rejected)
# A variable whose initializer has no single specific type must be annotated
# instead of inferred.
# expect: AP2012
value = 1 if True else "s"
