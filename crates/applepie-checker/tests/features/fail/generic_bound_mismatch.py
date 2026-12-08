# Feature: generic bounds are enforced
# expect: AP2032
def numeric[T: float](value: T) -> T:
    return value

numeric("not numeric")
