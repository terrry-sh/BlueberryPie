# Feature: Bare generic annotations (fail)
# STATIC_ANALYSER.md forbids "a generic type with omitted parameters": a bare
# `list`/`dict` annotation carries no element type, so no variable type could
# ever be fully inferred.
# expect: AP1009 AP1009
xs: list = []
table: dict = {}
