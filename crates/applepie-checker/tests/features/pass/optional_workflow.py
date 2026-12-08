# Feature: Working with Optionals
# The supported Optional workflow: keep `V | None` values in Optional-typed
# slots (variables, parameters, returns), compare them for presence with
# `==`/`!=` None, and pass them to operations that accept the union.
# expect: ok
d: dict[str, int] = {"a": 1}
maybe: int | None = get(d, "a")

def chain(v: int | None) -> int | None:
    return v

out: int | None = chain(maybe)
present: bool = out != None
print(out, present)
