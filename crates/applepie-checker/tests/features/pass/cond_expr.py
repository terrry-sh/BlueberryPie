# Feature: Conditional expressions
# `a if cond else b` type-checks; both branches join into a union when their
# types differ.
# expect: ok
def pick(x: int) -> str:
    return "yes" if x > 0 else "no"

def safe_div(a: int, b: int) -> float | str:
    return a / b if b != 0 else "div by zero"

print(pick(1), safe_div(4, 2))
