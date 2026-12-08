# Feature: Unannotated union from conditional expression (rejected)
# A conditional expression whose branches have different types joins into a
# union; a fresh variable needs one unambiguous type, so an explicit union
# annotation is required (see pass/cond_expr.py). The enclosing function's
# return inference hits the same union and fails too.
# expect: AP2012 AP2022
def pick(flag: bool):
    value = 1 if flag else "one"
    return value
