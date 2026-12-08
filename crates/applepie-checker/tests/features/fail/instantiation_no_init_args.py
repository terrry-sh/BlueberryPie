# Feature: Constructing a class without __init__ (rejected)
# A class with no `__init__` takes zero arguments.
# expect: AP2030
class NoInit:
    value: int

a: NoInit = NoInit()
b: NoInit = NoInit(1)