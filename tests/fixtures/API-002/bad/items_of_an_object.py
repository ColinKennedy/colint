def set_all(thing: Thing) -> None:
    for key, value in thing.items():
        use(key, value)
