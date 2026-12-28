def run(config, key):
    config["paths"][key] = 1
    consume(config["paths"])
