# upstream: dataclasses_usage.py
# adapted existing behavior only
# Feature: Dataclass synthesized records (pass)
# expect: ok
from dataclasses import dataclass
from typing import ClassVar, Final, Protocol

class Named(Protocol):
    name: str

@dataclass
class Employee:
    name: str
    employee_id: Final[int]
    active: bool = True
    species: ClassVar[str] = "human"

def display_name(value: Named) -> str:
    return value.name

employee: Employee = Employee("Ada", 7)
employee.name = "Augusta"
name: str = display_name(employee)
