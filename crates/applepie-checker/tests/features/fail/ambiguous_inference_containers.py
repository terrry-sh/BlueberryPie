# Feature: Ambiguous container inference (rejected)
# Inference must produce a single specific type; a conditional whose branches
# disagree at the top level is ambiguous.
# expect: AP2012
value = [1, 2] if True else "s"
