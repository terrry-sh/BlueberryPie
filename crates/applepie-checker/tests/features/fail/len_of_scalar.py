# Feature: len of a scalar (rejected)
# `len` accepts only sized values: str, list, and dict. A scalar has no
# static length.
# expect: AP2031
n: int = len(5)
