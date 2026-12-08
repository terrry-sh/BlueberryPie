# Feature: String forward references (fail)
# Quoted annotations ("C") defer resolution to runtime lookup — a dynamic
# mechanism the subset does not model. The checker rejects the deferred form
# itself (AP1012) instead of failing to parse: the syntax is valid Python,
# just excluded from ApplePie's restriction.
# expect: AP1012
class C:
    value: int

c: "C"
