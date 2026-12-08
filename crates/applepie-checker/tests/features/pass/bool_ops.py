# Feature: Boolean operations
# `and`, `or`, and `not` produce `bool`; comparisons produce `bool` too.
# expect: ok
flag: bool = True and False
other: bool = not True
cmp: bool = 1 < 2
mixed: bool = (1 > 0) or (2 < 1)
