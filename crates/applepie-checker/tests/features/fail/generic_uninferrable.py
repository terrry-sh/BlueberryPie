# expect: AP2032 AP2012
# M13: an empty list literal binds nothing, so `T` stays unsolved (AP2032);
# the unusable result then cascades into ambiguous inference for `u`.
def first[T](xs: list[T]) -> T:
    return xs[0]

u = first([])
