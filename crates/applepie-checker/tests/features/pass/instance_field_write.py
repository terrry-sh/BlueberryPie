# Feature: Field writes through an instance name
# Attribute assignment resolves the target's class from the variable's type,
# checking the value against the declared field type.
# expect: ok
class Accumulator:
    total: int

acc = Accumulator()
acc.total = 10
print(acc.total)
