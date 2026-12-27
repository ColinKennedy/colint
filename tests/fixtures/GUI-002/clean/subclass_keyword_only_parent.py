class Model(QSortFilterProxyModel):
    def __init__(self, rows, *, parent):
        super().__init__(parent)
        self.rows = rows
