class Window:
    def __init__(self):
        self.button = QPushButton()
        self._configure()

    def _configure(self):
        self._set_button_tooltip()

    def _set_button_tooltip(self):
        self.button.setToolTip("Open the selected item")
