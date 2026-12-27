try:
    work()
except ValueError as error:
    raise error from None
