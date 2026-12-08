# Feature: Immediately-invoked lambdas (ok)
# A lambda is a first-class callable: calling it in place checks arguments
# against its parameters and types the result from its body.
# expect: ok
result: int = (lambda x: x + 1)(2)
label: str = (lambda: "ready")()
print(result, label)
