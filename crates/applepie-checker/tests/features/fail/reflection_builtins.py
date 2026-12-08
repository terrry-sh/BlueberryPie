# Feature: Reflection builtins (fail)
# eval/exec/globals and the introspection builtins are the canonical dynamic
# escape hatches; they are not part of the checked prelude, so every use is
# an unresolved name.
# `isinstance` drives flow narrowing; `hasattr` returns a boolean without narrowing.
# expect: AP2001 AP2001 AP2001 AP2001 AP2001
eval("1 + 1")
exec("x = 1")
globals()
__import__("os")
type(1)
isinstance(1, int)
hasattr(1, "x")
