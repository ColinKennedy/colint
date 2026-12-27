try:
    work()
except ValueError:
    logger.exception("Failed")
    raise
