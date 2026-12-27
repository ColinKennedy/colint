class Runner:
    async def run(self, value: Thing | None, flag: bool):
        if flag and value is not None:
            use(value)
