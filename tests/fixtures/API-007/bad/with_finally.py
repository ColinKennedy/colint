class Runner:
    def run(self):
        try:
            work()
        except ValueError:
            raise
        finally:
            close()
