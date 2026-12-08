# Feature: Using print's result (rejected)
# `print` returns `None`; its result cannot be captured as a value.
# expect: AP2010
x: int = print("hi")
