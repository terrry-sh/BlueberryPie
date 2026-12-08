# expect: AP1011
# M13: methods cannot declare type parameters — call sites have no syntax
# to bind them, so accepting one would defer failure to confusing spots.
class C:
    def m[U](self, v: U) -> int:
        return 0
