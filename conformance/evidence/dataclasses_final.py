# upstream: dataclasses_final.py
# expect: AP2041 AP2041 AP2041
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
    version: ClassVar[Final[int]] = 1

def display_name(value: Named) -> str:
    return value.name

employee: Employee = Employee("Ada", 7)
employee.name = "Augusta"
name: str = display_name(employee)
employee.employee_id = 8
Employee.version = 2
Employee.employee_id = 9
