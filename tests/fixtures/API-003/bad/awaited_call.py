async def make() -> int:
    return 1

async def run():
    value: int = await make()
