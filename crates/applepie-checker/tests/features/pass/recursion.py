# Feature: Recursion
# A function may call itself; the recursive call resolves against the module
# declaration pass.
# expect: ok
def fact(n: int) -> int:
    if n <= 1:
        return 1
    return n * fact(n - 1)

print(fact(5))
