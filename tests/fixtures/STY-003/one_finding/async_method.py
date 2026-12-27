class Loader:
    async def load(self, name):
        self.log.exception("Could not load %s", name)
