from typing import NamedTuple

class Employee(NamedTuple):
    name: str
    employee_id: int
    active: bool = True

employee = Employee("Ada", 7)
other = Employee(name="Grace", employee_id=8, active=False)
print(employee)
print(employee.name, employee[1], employee[-1])
print(other)
print(employee + (1,))
