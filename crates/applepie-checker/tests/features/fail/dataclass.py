# Feature: Dataclass constructor and immutable qualified fields (fail)
# expect: AP2030 AP2031 AP2041
from dataclasses import dataclass
from typing import Final

@dataclass
class Employee:
    name: str
    employee_id: Final[int]

missing: Employee = Employee("Ada")
wrong: Employee = Employee("Ada", "one")
employee: Employee = Employee("Ada", 1)
employee.employee_id = 2
