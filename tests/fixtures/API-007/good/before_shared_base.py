try:
    work()
except KeyError:
    raise
except IndexError as error:
    raise error
except LookupError:
    # NOTE: Optional.
    pass
