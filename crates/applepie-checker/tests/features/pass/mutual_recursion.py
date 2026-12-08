# Feature: Mutual recursion
# Module-level functions may reference each other regardless of declaration
# order; signatures are collected before bodies are checked.
# expect: ok
def is_even(n: int) -> bool:
    if n == 0:
        return True
    return is_odd(n - 1)

def is_odd(n: int) -> bool:
    if n == 0:
        return False
    return is_even(n - 1)
