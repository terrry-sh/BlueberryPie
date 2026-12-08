# Feature: Recursion with inferred return type
# A recursive call during the body check resolves against the function's own
# declaration; the concrete base-case return fixes the inferred type.
# expect: ok
def fact(n: int):
    if n <= 1:
        return 1
    return n * fact(n - 1)

print(fact(5))