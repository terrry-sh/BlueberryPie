# Feature: Augmented assignment checks the receiver and result.
# expect: ok
x: int = 1
x += 1
x -= 1
x *= 2
ratio: float = 4.0
ratio /= 2
bits: int = 3
bits |= 4
bits &= 7
bits ^= 1
items: list[int] = [1]
alias: list[int] = items
items += (2, 3)
numbers: set[int] = {1, 2}
numbers |= {3}
numbers &= {1, 3}
numbers ^= {4}
numbers -= {4}
