# Feature: Method-local type mismatches are checked (rejected)
# Locals declared inside methods bind like any other local: assigning an int
# to a str local is an error, not a silent permissive fallback.
# expect: AP2010
class C:
    def m(self) -> None:
        n: int = 0
        s: str = n

print(C().m())
