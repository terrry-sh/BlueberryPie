# Feature: Chained comparisons preserve pairwise types.
# expect: ok
x: int = 5
if 1 < x < 5:
    print(x)
if 1 <= x != 8:
    print(x)

def first_right_operand_always_runs() -> int:
    result: bool = 1 < (middle := 2) < 3
    return middle
