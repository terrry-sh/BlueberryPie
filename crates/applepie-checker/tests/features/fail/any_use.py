# Feature: `Any` is rejected (no implicit Any)
# ApplePie requires fully resolved types; `Any` anywhere is a subset
# violation.
# expect: AP1006
x: Any = 5
