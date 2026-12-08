# Feature: Unannotated class field (rejected)
# Dataclass-style record members must declare their type (AP1005) — unlike
# module/function variables, which may infer.
# expect: AP1005
class Counter:
    value = 5
