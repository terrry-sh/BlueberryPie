# Feature: Aliased typing imports (ok)
# An import alias binds the type under the local name; annotations then use
# that spelling.
# expect: ok
from typing import List as L

xs: L[int] = [1]
print(xs[0])
