class Model(
    QAbstractTableModel,
):
    def __init__(self, rows):
        super().__init__(rows)
