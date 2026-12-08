# Feature: return in class body (rejected)
# A `return` in a class body is not valid Python (CPython: SyntaxError), so
# it fails with the same diagnostic as a module-level return.
# expect: AP0001
class C:
    v: int = 0
    return 1
