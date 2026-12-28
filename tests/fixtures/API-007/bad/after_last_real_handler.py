try:
    work()
except KeyboardInterrupt:
    raise
except TypeError:
    log()
except ValueError:
    raise
else:
    finish()
