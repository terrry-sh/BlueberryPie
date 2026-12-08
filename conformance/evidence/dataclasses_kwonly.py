# upstream: dataclasses_kwonly.py
# expect: AP2030
from dataclasses import KW_ONLY, dataclass, field


@dataclass
class Record:
    name: str
    _: KW_ONLY
    count: int = 0


one: Record = Record("a")
two: Record = Record("b", count=2)
bad: Record = Record("c", 3)


@dataclass(kw_only=True)
class Mixed:
    key: int = field(kw_only=False)
    value: str = ""


mixed: Mixed = Mixed(1, value="ok")
