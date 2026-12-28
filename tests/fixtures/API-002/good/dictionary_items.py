def set_all(attributes: dict[str, str]) -> None:
    for key, value in attributes.items():
        use(key, value)
