def set_all(config: dict[str, dict[str, str]]) -> None:
    for key, value in config["paths"].items():
        use(key, value)
