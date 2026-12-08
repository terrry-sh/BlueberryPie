# Feature: finite try/except flow.
# expect: ok
try:
    x = 1
except Exception:
    x = 2
