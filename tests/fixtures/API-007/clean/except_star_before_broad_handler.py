try:
    work()
except* TypeError:
    raise
except* Exception:
    log()
