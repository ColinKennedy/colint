def outer() -> str:
    def inner() -> str:
        return ""
    return inner()
