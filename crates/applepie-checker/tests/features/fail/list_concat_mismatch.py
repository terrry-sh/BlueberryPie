# Feature: List concatenation with mismatched element types (rejected)
# `+` on lists requires identical element types; a mixed concat would widen
# the result type silently.
# expect: AP2050
xs: list[int] = [1, 2] + ["a"]
