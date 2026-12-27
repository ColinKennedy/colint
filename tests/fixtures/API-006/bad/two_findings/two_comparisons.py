def run(value: Thing | None, other: Thing | None):
    if value is None or other is None:
        use(value)
