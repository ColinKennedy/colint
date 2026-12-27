def make() -> int:
    return 1

class Factory:
    def run(self):
        value: int = self.make()
