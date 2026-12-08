# Feature: Conditional calls use the ordinary checked argument binder.
# expect: AP2031
def first(value: int) -> int:
    return value

def second(value: int) -> int:
    return value + 1

flag: bool = True
answer: int = (first if flag else second)("wrong")
