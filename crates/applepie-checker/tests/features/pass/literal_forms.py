# Feature: Numeric and string literal forms
# Floats accept leading-dot and exponent spellings; strings interpret escape
# sequences, so `len` counts real characters.
# expect: ok
a: float = .5
b: float = 1.5e-2
c: float = 2e3
d: int = 42
neg: float = -0.5
msg: str = "tab\there"
nl: int = len("a\nb")
print(a, b, c, d, neg, msg, nl)
