def outer():
    """Outer.

    Raises:
        ValueError: Never directly raised.
    """
    class Inner:
        def run(self):
            raise ValueError()
    Inner().run()
