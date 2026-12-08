# Feature: homogeneous tuple slice bounds still require int.
# expect: AP2060
values: tuple[int, ...] = (1, 2, 3)
part = values["bad":]
