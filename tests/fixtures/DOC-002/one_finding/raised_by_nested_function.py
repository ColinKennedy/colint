def outer():
    """Outer.

    Raises:
        ValueError: Never directly raised.
    """
    def inner():
        raise ValueError()
    inner()
