class Report:
    def render(self):
        async def fetch(client, uri):
            return (await client.read_resource(uri)).contents

        return fetch
