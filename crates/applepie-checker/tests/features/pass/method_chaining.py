# Feature: Method chaining on call results
# An instance returned by a method or function exposes its members: the
# result's class is resolved through the callee's return annotation.
# expect: ok
class Inner:
    label: str

    def __init__(self, label: str) -> None:
        self.label = label

    def shout(self) -> str:
        return self.label + "!"

class Outer:
    def inner(self) -> Inner:
        return Inner("hi")

o: Outer = Outer()
print(o.inner().shout())
print(o.inner().label)
