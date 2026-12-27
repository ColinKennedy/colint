def run(value):
    if value:
        if value > 1:
            message = "Too large."
            raise ValueError(message)
