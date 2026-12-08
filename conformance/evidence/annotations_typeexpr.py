# upstream: annotations_typeexpr.py
# adapted existing behavior only
# Feature: Annotated variable declarations
# Public names must declare their type, and the initializer is checked
# against the annotation (no implicit Any).
# expect: ok
x: int = 5
y: str = "hello"
z: bool = True
w: float = 1.5
