class CustomWidget(QtWidgets.QWidget):
    def __init__(self):
        self.label = QtWidgets.QLabel()
        self.label.setToolTip("Label")

widget = CustomWidget()
