from dataclasses import dataclass

@dataclass
class Employee:
    name: str
    employee_id: int
    active: bool = True

e = Employee("Ada", 7)
print(e)
e.name = "Grace"
print(e.name, e == Employee("Grace", 7))
print(Employee(name="Lin", employee_id=8, active=False))
