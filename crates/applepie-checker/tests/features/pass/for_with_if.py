# Feature: Loops with conditionals and inference
# Combining `for`, `if`, and inferred locals type-checks across the body.
# expect: ok
def sum_positive(xs: list[int]) -> int:
    acc = 0
    for v in xs:
        if v > 0:
            acc = acc + v
    return acc

print(sum_positive([1, -2, 3]))
