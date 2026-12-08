# Feature: Dynamic attribute mutation (rejected)
# setattr/getattr/delattr and other runtime state changes are prohibited.
# expect: AP1007
class C:
    def f(self) -> int:
        setattr(self, "x", 1)
        return 0
