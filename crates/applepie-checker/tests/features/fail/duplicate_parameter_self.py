# Feature: Duplicate parameter including self (rejected)
# `self` participates in the same uniqueness rule: a method cannot redeclare
# it as a later parameter.
# expect: AP0001
class C:
    def m(self, self: int) -> None:
        print(self)
