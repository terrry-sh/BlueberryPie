# Feature: A short-circuit assignment is not definite after the condition.
# expect: AP2002
def choose(flag: bool) -> int:
    if flag and (number := 1):
        pass
    return number
