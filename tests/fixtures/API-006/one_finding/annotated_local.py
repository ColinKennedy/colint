def run():
    value: Thing | None = find()
    if value is not None:
        use(value)
