# Feature: Unresolved imports (rejected)
# Every import must resolve to `typing`, an ApplePie-checked module, or a
# trusted interface.
# expect: AP3001
import unknown_lib
