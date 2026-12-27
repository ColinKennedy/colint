class _PrivateClass:
    def public_method(self, value):
        if not value:
            return
        work()

class PublicClass:
    def _protected_method(self, value):
        if not value:
            return
        work()

    def __private_method(self, value):
        if not value:
            return
        work()

    def public_method(self, value):
        if not value:
            return
        work()

def _private_function(value):
    if not value:
        return
    work()

def public_function(value):
    if not value:
        return
    work()
