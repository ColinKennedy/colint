def run(
    thing,
    *,
    flag=False,
):
    consume(thing.value(), flag)
