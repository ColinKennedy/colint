class Window(Base):
    @override
    def event(self, event):
        self.handle(event.type())
