def run():
    """Run.

    Raises:
        ValueError: When broken.
    """
    try:
        dependency()
    except (KeyError, ValueError):
        raise
