# Feature: User definitions shadow builtins
# A module-level function with a builtin's name is an ordinary user
# declaration: every call resolves to it, not to the runtime helper it
# shadows.
# expect: ok
def len(a: str, b: str) -> int:
    return 0 if a == b else 2

n: int = len("apple", "pie")
m: int = len("x", "y")
print(n + m)
