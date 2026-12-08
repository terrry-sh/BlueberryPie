# Feature: Chained assignment evaluates one value and binds names right to left.
# expect: ok
x = y = 1
first: int = 0
second: int = 0
first = second = x + y
