# Feature: Duplicate parameter names (rejected)
# Two parameters with the same name is not valid Python (CPython:
# SyntaxError): the second binding would silently shadow the first.
# expect: AP0001
def f(x: int, x: str) -> int:
    return 1

print(f(1, "s"))
