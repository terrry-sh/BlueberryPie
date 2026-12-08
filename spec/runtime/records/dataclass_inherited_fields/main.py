from dataclasses import dataclass, field


def fresh() -> list[int]:
    return [1]


@dataclass(slots=True)
class Base:
    value: int
    marks: list[int] = field(default_factory=fresh, kw_only=True)

    def __post_init__(self) -> None:
        self.marks.append(self.value)


@dataclass(slots=True)
class Child(Base):
    extra: str


first = Child(2, "one")
second = Child(3, "two")
first.marks.append(9)
print(first)
print(second)
print(Child.__match_args__, Child.__slots__)
print(isinstance(first, Base))


@dataclass
class Prefilled:
    stored: int = field(default=7, init=False)


@dataclass(slots=True, repr=False, eq=False)
class Derived(Prefilled):
    label: str


print(Derived("a"), Derived("a") == Derived("b"), hasattr(Derived("c"), "__dict__"))
