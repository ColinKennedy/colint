def outer():
    """Outer."""
    def inner():
        """Inner.

        Raises:
            ValueError: When broken.
        """
        raise ValueError()
    inner()
