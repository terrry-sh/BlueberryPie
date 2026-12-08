class Resource:
    name: str

    def __init__(self, name: str) -> None:
        self.name = name

    def __enter__(self) -> str:
        print("open", self.name)
        return self.name

    def __exit__(self, kind: object, error: object, trace: object) -> bool:
        print("close", self.name, kind is None)
        return self.name == "suppress"

def process(name: str, fail: bool) -> None:
    try:
        with Resource(name) as label:
            print("work", label)
            if fail:
                raise ValueError("failed")
    finally:
        print("finally", name)

process("normal", False)
process("suppress", True)
try:
    process("fail", True)
except ValueError:
    print("caught failure")

try:
    with Resource("outer") as outer:
        with Resource("inner") as inner:
            print("nested", outer, inner)
finally:
    print("outer finally")
print("done")
