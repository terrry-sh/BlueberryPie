# Feature: Unannotated parameters (rejected)
# Every function parameter must declare its type (except `self`). A missing
# return type is now inferred from the body instead (see
# pass/return_inference.py); only the parameter is a violation here.
# expect: AP1002
def f(x):
    return x