from dataclasses import dataclass, field

@dataclass
class Config:
    label: str
    count: int = field(default=2, kw_only=True)
    enabled: bool = field(default=True)

@dataclass
class Required:
    code: int = field(kw_only=True)

left: Config = Config("left")
right: Config = Config("right", count=5)
print(left, right)
print(Config("extra", False, count=7))
print(Required(code=9))
