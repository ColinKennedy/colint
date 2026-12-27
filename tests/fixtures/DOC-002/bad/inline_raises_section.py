def collapse(path):
    """Collapse a path.

    Raises: IndexError if too many '..' occur within the path.
    """
    return dependency(path)
