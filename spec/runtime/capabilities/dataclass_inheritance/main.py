from dataclasses import dataclass

print('must not run')

@dataclass
class Base:
    value: int

@dataclass
class Child(Base):
    extra: int
