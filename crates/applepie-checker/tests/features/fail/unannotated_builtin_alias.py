# Feature: Unannotated builtin alias (rejected)
# A builtin bound to a fresh name has no declared parameter types; an
# explicit Callable annotation keeps every call through it checked.
# expect: AP2012
mylen = len
