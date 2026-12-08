# Feature: Multiple statements on one line (unsupported)
# Semicolon-separated suites defeat the line-oriented block grammar; one
# statement per line keeps spans and flow analysis precise.
# expect: AP0001
x = 1; y = 2
