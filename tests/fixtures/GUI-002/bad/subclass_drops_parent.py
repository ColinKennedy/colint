class Model(QAbstractListModel):
    def __init__(self, parent=None):
        super().__init__()
        self.parent_name = parent
