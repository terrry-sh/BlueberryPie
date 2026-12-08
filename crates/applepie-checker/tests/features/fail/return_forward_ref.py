# Feature: Return inference across forward references (rejected)
# Return types are inferred in source order, so calling a function defined
# later in the module resolves to an unresolved type during the body check.
# Declare such a function's return type explicitly.
# expect: AP2022
def first():
    return second()

def second():
    return 5

print(first())