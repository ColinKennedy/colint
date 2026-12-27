def run(config, key):
    consume(config["paths"])
    config["paths"][key] = 1
