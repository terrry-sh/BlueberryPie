# Feature: Statements in class bodies (rejected)
# A class body is a record declaration plus methods. Conditional fields
# would never reach the class's field table, so control flow and expression
# statements are rejected outright.
# expect: AP2103
class C:
    ok: int = 1
    if 1 > 0:
        flag: bool = True

c = C()
print(c.flag)
