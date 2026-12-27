try:
    work()
except ValueError:
    raise RuntimeError("Failed")
