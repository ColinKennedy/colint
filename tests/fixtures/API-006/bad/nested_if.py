def run(value: Thing | None, flag):
    if flag:
        if value is None:
            use(value)
