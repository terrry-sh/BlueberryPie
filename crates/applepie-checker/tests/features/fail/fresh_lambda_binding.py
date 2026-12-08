# Feature: Fresh lambda bindings (rejected)
# Lambda parameters cannot carry annotations in the grammar, so a bare
# binding would accept any argument type. Bind through a `Callable[...]`
# annotation instead (see pass/lambda.py).
# expect: AP2012
g = lambda x: x * 2
