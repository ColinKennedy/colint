def run():
    """Run.

    Raises:
        ValueError: When broken.
    """
    try:
        dependency()
    except ValueError as error:
        log(error)
        raise error
