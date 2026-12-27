def run():
    r'''Run.

    Raises:

        errors.ValueError: When broken.

    '''
    try:
        dependency()
    except KeyError:
        raise
