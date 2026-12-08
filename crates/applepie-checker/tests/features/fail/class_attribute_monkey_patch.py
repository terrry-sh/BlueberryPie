# Feature: Class-attribute monkey patching (fail)
# Assigning to a class attribute from outside replaces a declared method —
# dynamic attribute mutation on a type object.
# expect: AP2040
class C:
    def m(self) -> int:
        return 1

C.m = None
