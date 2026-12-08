# Feature: Each adjacent comparison must be type-correct.
# expect: AP2050 AP2050
if 1 < "bad" < 3:
    pass
