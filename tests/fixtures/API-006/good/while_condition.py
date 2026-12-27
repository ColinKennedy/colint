def run(value: Thing | None):
    while value is not None:
        value = value.parent
