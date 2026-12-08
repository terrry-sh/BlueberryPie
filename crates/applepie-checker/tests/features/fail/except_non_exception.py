# Feature: except requires an admitted exception class.
# expect: AP2060
try:
    pass
except int:
    pass
