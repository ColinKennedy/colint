class Factory:
    def make(self) -> int:
        return 1

    def run(self):
        value: int = self.make()
