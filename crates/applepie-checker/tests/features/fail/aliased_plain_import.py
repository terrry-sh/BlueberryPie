# Feature: Aliased plain imports still obey the static module boundary.
# M28 accepts alias syntax, but an unresolved module remains an AP3001 error.
# expect: AP3001
import unavailable as alias
