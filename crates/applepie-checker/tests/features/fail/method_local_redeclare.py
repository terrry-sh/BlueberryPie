# Feature: Redeclaration inside methods is checked (rejected)
# Method bodies participate in same-scope redeclaration rules: a second
# annotation with a different type is rejected.
# expect: AP2011
class C:
    def m(self) -> None:
        x: int = 1
        x: str = "s"

print(C().m())
