try:
    work()
except KeyboardInterrupt:
    raise
except BaseException:
    log()
