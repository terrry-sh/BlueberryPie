# Feature: Union aliases (pass)
# Implicit aliases may be unions (`Opt = int | None`) and compose in any
# type position, including as generic arguments — the pipe is the alias
# spelling of a union (typing spec, "type aliases").
# expect: ok
Opt = int | None

L = list[Opt]


def f(xs: L) -> int:
    total: int = 0
    for x in xs:
        if x != None:
            total = total + x
    return total
