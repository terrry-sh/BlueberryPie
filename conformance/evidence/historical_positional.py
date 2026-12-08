# upstream: historical_positional.py
# adapted existing behavior only
# Feature: Union types
# A value of any union member is accepted; unions flow through parameters,
# returns, and annotated variables. `== None` / `!= None` conditions narrow
# a union-typed variable inside branches (see pass/none_narrowing.py).
# expect: ok
def identity(x: int | str) -> int | str:
    return x

def pick(flag: bool) -> int | str:
    if flag:
        return 1
    return "one"

result: int | None = None
