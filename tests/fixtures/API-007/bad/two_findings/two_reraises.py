try:
    work()
except TypeError:
    raise
except ValueError as error:
    # Nothing below handles it differently.
    raise error
