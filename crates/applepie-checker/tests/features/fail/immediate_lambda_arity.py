# Feature: Lambda call arity (rejected)
# An immediately-invoked lambda enforces its own parameter count.
# expect: AP2030
result: int = (lambda x: x + 1)(2, 3)
