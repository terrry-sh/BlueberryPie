# Feature: Infinite loop as a total function body
# `while True:` cannot fall through (the subset has no `break`), so a
# function that returns only inside the loop still returns on every path.
# expect: ok
def countdown() -> int:
    n: int = 10
    while True:
        if n == 0:
            return 0
        n = n - 1
