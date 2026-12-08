from dataclasses import dataclass

print("must not run")

@dataclass(frozen=True)
class Item:
    value: int
