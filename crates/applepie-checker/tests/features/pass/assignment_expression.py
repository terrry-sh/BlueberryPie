# Feature: Assignment expressions bind a statically typed value.
# expect: ok
if (n := 10) > 5:
    print(n)
