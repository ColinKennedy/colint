def outer():
    def inner(value):
        if not value:
            return
        work()
    inner(1)
