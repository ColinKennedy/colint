def run(config: Config, names: Names) -> None:
    for name in names:
        use(config["paths"].get(name))
