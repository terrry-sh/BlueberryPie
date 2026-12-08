# Feature: String member access (rejected)
# Values of type `str` expose no members statically: the stdlib method surface
# (`upper`, `split`, ...) is not part of the checked prelude.
# expect: AP2001
shout: str = "hello".upper()
