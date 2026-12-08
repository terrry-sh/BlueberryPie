# Feature: Return type inference
# A function may omit its `->` annotation when every return path produces the
# same specific type (including no returns at all, which infers None). Calls
# then resolve against the inferred type. Ambiguous returns are AP2022 (see
# fail/ambiguous_return_inference.py).
# expect: ok
def add_one(x: int):
    return x + 1

def greet(name: str):
    return "hello " + name

def make_list():
    return [1, 2, 3]

def nothing():
    x = 1

def is_positive(n: int):
    if n > 0:
        return True
    return False

print(add_one(1), greet("a"))