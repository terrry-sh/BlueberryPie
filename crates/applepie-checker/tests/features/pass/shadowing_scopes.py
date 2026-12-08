# Feature: Shadowing across scopes (ok)
# A function-local declaration may shadow a module variable under a new
# type; the module binding is untouched.
# expect: ok
count: int = 0

def tick() -> str:
    count: str = "ticked"
    return count

print(tick())
