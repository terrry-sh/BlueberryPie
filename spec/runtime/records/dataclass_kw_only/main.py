from dataclasses import KW_ONLY, dataclass

@dataclass(kw_only=True)
class Point:
    x: int
    y: int = 3

@dataclass
class Labelled:
    label: str
    _: KW_ONLY
    count: int = 1

@dataclass
class Mixed:
    first: int = 1
    _: KW_ONLY
    second: int

point: Point = Point(x=4)
labelled: Labelled = Labelled("sample", count=2)
print(point, labelled)
print(Point(y=7, x=5))
print(Mixed(second=9))
