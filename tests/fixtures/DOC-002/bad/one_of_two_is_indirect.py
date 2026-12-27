def run(value):
    """Run.

    Raises:
        ValueError: When the value is bad.
        KeyError: When the key is missing,
            which only a dependency reports.
    """
    if not value:
        raise ValueError(
            "bad value"
        )
    dependency(value)
