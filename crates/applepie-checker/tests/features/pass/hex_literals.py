# Feature: Hexadecimal / binary / octal integer literals (pass)
# Python's full integer lexical grammar: `0x`, `0b`, `0o` prefixes and `_`
# separators (the typing-spec conformance suite uses `0x` forms in its
# `Literal` tests, so the lexicon must admit them).
# expect: ok
mask: int = 0xFF
low: int = 0b101
perm: int = 0o755
big: int = 1_000_000
