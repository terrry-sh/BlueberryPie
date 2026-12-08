# Feature: General object identity remains outside the checked subset.
# expect: AP0001
x: int = 1
y: int = 2
if x is y:
    pass
