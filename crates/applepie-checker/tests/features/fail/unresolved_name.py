# Feature: Unresolved names (rejected)
# A name that cannot be resolved to a declared type is an error, never an
# implicit `Any`.
# expect: AP2001
x: int = missing
