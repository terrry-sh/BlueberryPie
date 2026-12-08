def fill(v: int | None) -> int:
    if v == None:
        v = 0          # rebinding inside the branch updates the view
    return v           # v is `int` here on every path

def unwrap(v: int | None) -> int:
    if v == None:
        return 0       # an always-exiting branch contributes nothing
    return v           # so `v` is `int` below the statement
