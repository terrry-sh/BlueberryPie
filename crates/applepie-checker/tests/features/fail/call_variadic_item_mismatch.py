# Feature: Every value captured by typed *args is checked
# expect: AP2031
def f(*values: int) -> int:
    return 0

f(1, "bad")
