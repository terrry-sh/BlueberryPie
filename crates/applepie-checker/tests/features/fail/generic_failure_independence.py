# expect: AP2032 AP2012 AP2010
# M13+M14: failures are independent — an unsolvable generic inference and
# its `<error>` cascade do not mask an unrelated protocol-slot type error;
# the ordered codes also lock inference-before-slot diagnostics.
def first[T](xs: list[T]) -> T:
    return xs[0]

class Has(Protocol):
    item: int

u = first([])
h: Has = 5
