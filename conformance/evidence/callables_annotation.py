# upstream: callables_annotation.py
# adapted existing behavior only
# Feature: Keyword arguments and positional-only/keyword-only parameters
# expect: ok
def f(x: int, /, y: str = "y", *, enabled: bool = True) -> str:
    if enabled:
        return y
    return "off"

a: str = f(1)
b: str = f(1, enabled=False, y="yes")
