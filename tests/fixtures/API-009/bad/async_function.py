async def run():
    with contextlib.suppress(Exception):
        await work()
