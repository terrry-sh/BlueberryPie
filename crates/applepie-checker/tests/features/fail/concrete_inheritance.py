# Feature: Concrete class inheritance (rejected)
# Classes may derive only from Protocol-derived bases; inheriting from a
# concrete class is a subset violation.
# expect: AP1001
class Widget:
    value: int

class Button(Widget):
    label: str
