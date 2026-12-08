# Feature: Decorators (fail)
# A decorator replaces the annotated function with whatever the decorator
# returns, which cannot be modeled statically without evaluating user code.
# expect: AP0001
@log
def f(x: int) -> int:
    return x
