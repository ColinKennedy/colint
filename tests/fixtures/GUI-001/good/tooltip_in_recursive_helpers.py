class Window:
    def __init__(self):
        self.button = QPushButton()
        self._configure()

    def _configure(self):
        self._set_tooltip()

    def _set_tooltip(self):
        self._configure()
        self.button.setToolTip("Open")
