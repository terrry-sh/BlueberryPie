# Feature: Conditional callees require one checked signature.
# expect: AP2001
def from_int(value: int) -> int:
    return value

def from_str(value: str) -> int:
    return 1

flag: bool = True
answer: int = (from_int if flag else from_str)(1)
