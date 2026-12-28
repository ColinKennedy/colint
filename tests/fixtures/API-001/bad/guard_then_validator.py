def run(value):
    if value is None:
        return
    if value < 0:
        raise ValueError(value)
