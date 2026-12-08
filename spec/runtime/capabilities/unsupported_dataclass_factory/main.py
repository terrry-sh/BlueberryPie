from dataclasses import dataclass, field

def empty() -> list[int]:
    return []

print("must not run")

@dataclass
class Bag:
    values: list[int] = field(default_factory=empty)
