try:
    work()
except ValueError as error:
    raise RuntimeError("Failed") from error
