try:
    try:
        work()
    except ValueError:
        raise
except Exception:
    log()
