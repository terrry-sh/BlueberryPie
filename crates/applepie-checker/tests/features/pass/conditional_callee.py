# Feature: Calling through a conditional expression with one checked signature.
# expect: ok
def double(x: int) -> int:
    return x * 2

def triple(x: int) -> int:
    return x * 3

flag = 1 > 0
n: int = (double if flag else triple)(5)
