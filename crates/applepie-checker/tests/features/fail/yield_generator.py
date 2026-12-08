# Feature: Generators (fail)
# yield makes the function a generator whose type is a lazy iterator,
# outside the eager value model of the subset.
# expect: AP0001
def g():
    yield 1
