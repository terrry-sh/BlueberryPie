# Feature: Branch assignment without else (rejected)
# Without an `else`, one path skips the chain entirely, so a variable
# assigned only inside the branches may be read unassigned afterwards.
# expect: AP2002
def classify(n: int) -> str:
    if n > 0:
        label = "pos"
    elif n < 0:
        label = "neg"
    return label

print(classify(5))
