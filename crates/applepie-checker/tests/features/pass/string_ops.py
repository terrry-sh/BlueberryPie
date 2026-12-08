# Feature: String operations
# String literals concatenate with `+`, compare, and work with `len`.
# expect: ok
s: str = "apple" + "pie"
print(s)
print(len("hello"))
flag: bool = "a" < "b"
