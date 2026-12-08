# Feature: Power operator (unsupported)
# `**` is outside the checked arithmetic surface (`+ - * /` only).
# expect: AP0001
def square(a: int) -> int:
    return a ** 2
