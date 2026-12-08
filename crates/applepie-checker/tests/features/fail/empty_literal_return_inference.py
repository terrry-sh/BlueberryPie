# Feature: Inferring a return type from an empty literal (rejected)
# A body returning only `[]`/`{}` would bind the function's result to a
# container with implicit-`Any` elements; an explicit annotation is required.
# expect: AP2022
def make():
    return []
