def collapse(parts):
    """Collapse a path.

    Raises: IndexError if too many '..' occur within the path.
    """
    if not parts:
        raise IndexError("empty")
