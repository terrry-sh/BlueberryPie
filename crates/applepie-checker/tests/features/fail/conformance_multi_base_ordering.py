# expect: AP2101 AP2102
# M15: declaration conformance checks bases in written order — one
# diagnostic per failing base, first base's missing member before second
# base's incompatible field.
class WantsRead(Protocol):
    def read(self) -> int:
        return 0

class WantsTag(Protocol):
    tag: int

class Impl(WantsRead, WantsTag):
    tag: str
