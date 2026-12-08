# upstream: namedtuples_define_class.py
# adapted existing behavior only
# expect: ok
from typing import NamedTuple


class Employee(NamedTuple):
    name: str
    employee_id: int
    active: bool = True


employee: Employee = Employee("Ada", 7)
other: Employee = Employee(name="Grace", employee_id=8, active=False)
name: str = employee.name
identifier: int = employee[1]
last: bool = employee[-1]
record: tuple[str, int, bool] = employee
extended: tuple[str, int, bool, int] = employee + (1,)


def employee_name(item: Employee) -> str:
    return item.name


items: list[Employee] = [employee, other]
selected: str = employee_name(items[0])
