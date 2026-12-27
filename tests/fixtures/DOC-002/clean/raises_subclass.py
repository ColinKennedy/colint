class BrokenError(ValueError):
    pass

def run():
    """Run.

    Raises:
        ValueError: When broken.
    """
    raise BrokenError()
