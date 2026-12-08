# Feature: Ambiguous return inference (rejected)
# A function without a `->` annotation infers its return type from the body.
# If the returns disagree, or a path can fall off the end (returning None),
# the union is not a single specific type and an annotation is required.
# expect: AP2022
def classify(x: int):
    if x > 0:
        return 1
    return "positive"