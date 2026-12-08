# upstream: dataclasses_postinit.py
# expect: AP2040 AP2102
from dataclasses import InitVar, dataclass, field


@dataclass
class Record:
    raw: InitVar[str]
    value: int = field(init=False, default=0)

    def __post_init__(self, raw: int) -> None:
        return None


record: Record = Record("source")
value: int = record.value
print(record.raw)
