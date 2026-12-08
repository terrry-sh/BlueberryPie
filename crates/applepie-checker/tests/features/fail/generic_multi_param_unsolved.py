# expect: AP2020 AP2032 AP2012
# M13: when a call leaves several type parameters unsolved, the AP2032
# message lists them in declaration order ([K, V], never shuffled); the
# unusable result then cascades into ambiguous inference for the target.
def make[K, V](x: int) -> K:
    return None

u = make(1)
print(u)
