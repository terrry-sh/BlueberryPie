# Feature: Local inference
# Function-local plain assignments infer a single unambiguous type; ambiguous
# or unresolved inference is AP2012 (see fail/ambiguous_inference.py).
# expect: ok
def total(values: list[int]) -> int:
    result = 0
    for value in values:
        result = result + value
    return result

def sign(n: int) -> str:
    label = "zero"
    if n > 0:
        label = "positive"
    return label
