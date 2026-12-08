# Feature: Methods and functions may share a name (ok)
# A method's inferred return type belongs to its class only; a module-level
# function with the same name keeps its own signature.
# expect: ok
def run() -> int:
    return 1

class Machine:
    def run(self):
        return "started"

n: int = run()
s: str = Machine().run()
print(n, s)
