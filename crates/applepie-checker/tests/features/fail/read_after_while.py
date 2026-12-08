# Feature: Reading a loop-local after the loop (rejected)
# A name assigned only inside a `while`/`for` body is not definite after the
# loop: the body may run zero times.
# expect: AP2002
def f(n: int) -> int:
    i: int = 0
    while i < n:
        last = i * 2
        i = i + 1
    return last
