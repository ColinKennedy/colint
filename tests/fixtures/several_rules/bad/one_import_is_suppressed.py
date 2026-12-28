def source() -> str:
    return "ok"

def consumer():
    value: str = source()
    import os
    assert value
    return ""

def ignored():
    import sys  # colint: ignore[STY-001]
