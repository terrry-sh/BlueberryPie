# Feature: None narrowing through elif chains (ok)
# Later arms of a chain inherit the earlier conditions' false sides: after
# `if v == None`, the `elif` sees `v` as plain `int`.
# expect: ok
def describe(v: int | None) -> str:
    if v == None:
        return "none"
    elif v > 5:
        return "big"
    else:
        return "small"

print(describe(None), describe(1), describe(9))
