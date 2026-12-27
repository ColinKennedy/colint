try:
    work()
except (
    TypeError,
    ValueError,
) as error:
    # NOTE: Optional.
    pass
