# Feature: Instance field write type check (rejected)
# Writing through an instance name checks against the field's declared type,
# same as a write through `self`.
# expect: AP2203
class Accumulator:
    total: int

acc = Accumulator()
acc.total = "many"
