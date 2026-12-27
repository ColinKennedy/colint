def find(items) -> str | None:
    for item in items:
        if item:
            return item
    return ""  # not found
