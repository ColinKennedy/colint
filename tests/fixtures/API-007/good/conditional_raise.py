try:
    work()
except ValueError:
    if fatal:
        raise
