# Feature: Mixed numeric arithmetic
# int/float arithmetic follows Python's numeric tower: `+ - * /` across
# int and float produce float when a float is involved.
# expect: ok
x: float = 1 + 0.5
y: int = 1 + 2
z: float = 2.5 - 1
q: float = 10 / 4
