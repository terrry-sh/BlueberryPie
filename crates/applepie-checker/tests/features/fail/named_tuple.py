# expect: AP2030 AP2031 AP2040 AP2060 AP2041 AP2060 AP2010
from typing import NamedTuple


class Employee(NamedTuple):
    name: str
    employee_id: int


missing: Employee = Employee("Ada")
wrong: Employee = Employee("Ada", "seven")
employee: Employee = Employee("Ada", 7)
bad_field: int = employee.missing
bad_index: int = employee[2]
employee.name = "Grace"
employee[0] = "Grace"
from_tuple: Employee = ("Ada", 7)
