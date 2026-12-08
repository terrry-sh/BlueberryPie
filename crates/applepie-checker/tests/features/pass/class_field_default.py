# Feature: Class field defaults
# Annotated class fields may carry an initializer; the default must match the
# declared type.
# expect: ok
class Config:
    retries: int = 3
    label: str = "default"
