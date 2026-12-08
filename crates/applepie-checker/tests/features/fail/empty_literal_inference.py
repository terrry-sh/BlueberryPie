# Feature: Inferring a type from an empty literal (rejected)
# A fresh variable bound to `[]` or `{}` has no element information; its
# element type would be implicit `Any`, which the subset forbids. Annotate
# the container instead (see pass/annotated_empty_containers.py).
# expect: AP2012
xs = []
