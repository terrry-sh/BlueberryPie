from dataclasses import dataclass, field, InitVar

@dataclass(repr=False, match_args=False)
class Quiet:
    value: int

@dataclass(slots=True, order=True, unsafe_hash=True)
class Point:
    x: int
    y: int = 2

@dataclass(frozen=True)
class Frozen:
    value: int

quiet = Quiet(3)
point = Point(1)
print(repr(quiet)[0], hasattr(Quiet, '__match_args__'))
print(Point.__slots__, Point.__match_args__)
print(hasattr(point, '__dict__'), hasattr(quiet, '__dict__'))
print(point, point.__repr__(), point.__eq__(Point(1)), point.__ne__(Point(2)))
print(Point(1, 9) < Point(2, 0), Point(1, 9).__lt__(Point(2, 0)))
print(Point(1).__hash__(), Point(1).__hash__() == Point(1).__hash__())
old_hash = point.__hash__()
point.x = 9
print(old_hash != point.__hash__())
frozen = Frozen(5)
print(frozen.__hash__(), Frozen(5) == frozen)
try:
    frozen.__setattr__('value', 8)
except Exception:
    print('frozen', frozen.value)
