# Feature: `_` digit separators in numeric literals (pass)
# Python allows underscores between digits (`1_000_000`); the lexer folds
# them before parsing the integer value.
# expect: ok
million: int = 1_000_000
hex_too: int = 0xFF_FF
