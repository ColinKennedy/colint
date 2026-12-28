def is_clean(result: Report) -> bool:
    return not any(result.get(key) for key in ("unsafe", "wrong"))
