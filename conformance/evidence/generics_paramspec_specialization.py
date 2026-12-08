# upstream: generics_paramspec_specialization.py
# adapted existing behavior only
# expect: ok
# M13: a generic function's type parameter is solved from the call arguments.

def first[T](xs: list[T]) -> T:
    return xs[0]

h: str = first(["a", "b"])
i: int = first([10, 20])
