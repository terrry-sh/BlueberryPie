# expect: ok
# M13: multi-parameter solving at one call site (`pair_of[T, U]`) and
# polymorphic composition — a generic call inside another generic body
# binds the callee's parameter to the caller's variable.
class Pair[T, U]:
    left: T
    right: U

    def __init__(self, l: T, r: U) -> None:
        self.left = l
        self.right = r

def pair_of[T, U](l: T, r: U) -> Pair[T, U]:
    return Pair(l, r)

def wrap[U](v: U) -> list[U]:
    return [v]

p: Pair[int, str] = pair_of(1, "x")
n: int = p.left
w = wrap(pair_of(2, "y").right)
s: str = w[0]
print(n, s)
