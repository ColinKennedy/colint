try:
    work()
except KeyboardInterrupt:
    raise
# Everything else is logged.
except:
    log()
finally:
    close()
