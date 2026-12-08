# Feature: Missing return path (rejected)
# A function with a declared non-None return type must return on every path;
# falling off the end is an error.
# expect: AP2204
def f(x: int) -> int:
    if x > 0:
        return 1