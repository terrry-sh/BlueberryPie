# Feature: str-typed expressions interpolate without formatting dispatch.
# expect: ok
class Person:
    name: str

    def __init__(self, name: str) -> None:
        self.name = name

person = Person("Ada")
names: list[str] = ["Grace"]
def suffix() -> str:
    return "!"

message: str = f"Hello {person.name} and {names[0]}"
called: str = f"Welcome{suffix()}"
braced: str = f"Value { {'x': 'y'}['x'] }"
multiline: str = f"""Hello {person.name}
and {names[0]}"""
