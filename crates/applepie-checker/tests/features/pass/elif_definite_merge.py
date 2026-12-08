# Feature: Definite assignment through an elif chain (ok)
# A local assigned in every branch of if/elif/else is definitely assigned
# after the statement.
# expect: ok
def classify(n: int) -> str:
    if n > 0:
        label = "pos"
    elif n < 0:
        label = "neg"
    else:
        label = "zero"
    return label

print(classify(5))
