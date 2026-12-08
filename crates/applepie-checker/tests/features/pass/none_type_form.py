# Feature: None as a type form (pass)
# `None` is a valid annotation spelling for the None type (typing spec,
# "special types"): variables, parameters, and return annotations.
# expect: ok
x: None = None


def only_none() -> None:
    return None
