try:
    work()
except ValueError:
    count += 1
    raise
